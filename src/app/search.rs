// --- Búsqueda ---------------------------------------------------------------
//
// Un solo atajo, `/`; lo que se escribe decide el alcance. Sin `*` se
// filtra la carpeta actual en memoria; con `*` delante se recorre el
// subárbol entero, y ese recorrido se hace UNA sola vez por sesión: las
// teclas siguientes solo vuelven a puntuar lo ya recogido.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::config::SEARCH_RANK_LIMIT;
use crate::fs::search::{self, Query, RecursiveSearch};

use super::App;
use super::state::{Flow, Mode, SearchResults};

// Las teclas del buscador, el filtro local y el recorrido recursivo con su
// re-puntuación.
impl App {
    pub(super) fn on_key_search(&mut self, k: KeyEvent) -> Flow {
        match k.code {
            KeyCode::Esc => self.cancel_search(),
            KeyCode::Enter => self.accept_search(),
            KeyCode::Backspace => {
                if let Mode::Search { query, .. } = &mut self.mode {
                    query.raw.pop();
                }
                self.refresh_search();
            }
            KeyCode::Down => self.move_search_cursor(1),
            KeyCode::Up => self.move_search_cursor(-1),
            // Las letras se escriben; Ctrl y Alt quedan libres para atajos.
            KeyCode::Char(c)
                if !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                if let Mode::Search { query, .. } = &mut self.mode {
                    query.raw.push(c);
                }
                self.refresh_search();
            }
            _ => {}
        }
        Flow::Continue
    }

    pub(super) fn open_search(&mut self) {
        self.search_backup = Some((self.visible_paths(), self.selected().map(|e| e.path.clone())));
        self.mode = Mode::Search {
            query: Query::default(),
            results: SearchResults::default(),
            cursor: 0,
        };
        // Sesión nueva: el freno del ranker no debe arrastrar lo que costó la
        // búsqueda anterior ni cuándo terminó.
        self.rank_pending = false;
        self.last_rank = None;
        self.rank_cost = Duration::ZERO;
    }

    /// Recalcula lo que se ve tras cada cambio de la consulta.
    fn refresh_search(&mut self) {
        let mut recursiva = false;
        {
            let Mode::Search { query, results, cursor } = &mut self.mode else { return };
            *cursor = 0;
            if query.is_recursive() {
                recursiva = true;
            } else {
                self.filtered = search::filter_local(&self.entries, query.pattern());
                self.cursor = 0;
                // Volver al alcance local invalida lo recogido: el recorrido
                // que lo llenaba se corta aquí y lo dejaría a medias. `Drop`
                // levanta la bandera de cancelación: nada de dejar un
                // recorrido girando un disco externo que ya no le importa a
                // nadie.
                *results = SearchResults::default();
            }
        }
        if recursiva {
            // En memoria y nada más: `results.paths` ya está recogido. Y esta
            // sí se puntúa en el acto, sin esperar al `Tick`: el freno es para
            // el goteo de lotes del recorrido, que no lo pide nadie; una tecla
            // es una consulta nueva que el usuario está mirando.
            self.rerank_now();
            // La regla que sostiene toda la búsqueda recursiva: si el
            // recorrido ya está en marcha, escribir no vuelve a tocar el disco.
            if self.search.is_none() {
                self.search = Some(RecursiveSearch::start_with_limit(
                    self.cwd.clone(),
                    self.opts.show_hidden,
                    self.search_limit,
                    self.tx.clone(),
                ));
            }
        } else {
            self.search = None;
        }
        self.update_preview();
        self.request_visible_sizes();
    }

    /// Vuelve a puntuar contra la consulta actual todo lo que lleva recogido
    /// el recorrido recursivo. Es la pasada cara —una `String` y una
    /// puntuación difusa por ruta—, así que quien la llama decide cuándo toca:
    /// una tecla la pide en el acto, y el goteo de lotes pasa por el freno de
    /// `on_event(Tick)`.
    pub(super) fn rerank_now(&mut self) {
        let arranque = Instant::now();
        if let Mode::Search { query, results, cursor } = &mut self.mode
            && query.is_recursive()
        {
            results.ranked =
                search::rank_paths(&results.paths, &self.cwd, query.pattern(), SEARCH_RANK_LIMIT);
            *cursor = (*cursor).min(results.ranked.len().saturating_sub(1));
        }
        self.rank_pending = false;
        self.rank_cost = arranque.elapsed();
        self.last_rank = Some(Instant::now());
    }

    /// `Enter`: el filtro local se queda puesto y la consulta se memoriza para
    /// `n` / `N`; un resultado recursivo lleva a su carpeta contenedora.
    fn accept_search(&mut self) {
        // El `Enter` puede llegar antes de que el `Tick` resuelva una
        // re-puntuación pendiente, y lo que se abre tiene que ser lo que elige
        // la consulta de ahora, no lo que quedó puntuado del lote anterior.
        if self.rank_pending {
            self.rerank_now();
        }
        let Mode::Search { query, results, cursor } = &self.mode else { return };
        let recursiva = query.is_recursive();
        let patron = query.pattern().to_string();
        let elegido = if recursiva { results.ranked.get(*cursor).cloned() } else { None };

        self.mode = Mode::Normal;
        self.search = None;
        self.search_backup = None;

        if !recursiva {
            // El filtro sobrevive hasta que se cambie de carpeta.
            self.last_query = (!patron.is_empty()).then_some(patron);
            return;
        }
        if let Some(destino) = elegido
            && let Some(padre) = destino.parent()
        {
            self.goto(padre.to_path_buf());
            if self.select_path(&destino) {
                self.update_preview();
                self.request_visible_sizes();
            }
        }
    }

    /// `Esc`: se cancela el recorrido y la columna central vuelve a como estaba.
    fn cancel_search(&mut self) {
        self.mode = Mode::Normal;
        self.search = None;
        // No queda nada que puntuar: los resultados se van con el modo.
        self.rank_pending = false;
        self.restore_listing();
        self.update_preview();
        self.request_visible_sizes();
    }

    /// Deshace el filtro de la búsqueda a partir de la instantánea de paths.
    fn restore_listing(&mut self) {
        let Some((visibles, seleccionado)) = self.search_backup.take() else { return };
        let indice: HashMap<&Path, usize> =
            self.entries.iter().enumerate().map(|(i, e)| (e.path.as_path(), i)).collect();
        // Lo que ya no exista se cae solo; el resto conserva su orden.
        self.filtered = visibles.iter().filter_map(|p| indice.get(p.as_path()).copied()).collect();
        self.cursor = 0;
        if let Some(p) = seleccionado {
            self.select_path(&p);
        }
        self.clamp_cursor();
    }

    /// En búsqueda recursiva el cursor recorre los resultados; en la local, la
    /// propia columna, que ya está filtrada.
    fn move_search_cursor(&mut self, delta: isize) {
        if !matches!(&self.mode, Mode::Search { query, .. } if query.is_recursive()) {
            // `move_cursor` pasa por `set_cursor`, que ya pide la vista
            // previa: en modo local el cursor ES el de la columna normal.
            self.move_cursor(delta);
            return;
        }
        if let Mode::Search { results, cursor, .. } = &mut self.mode {
            let ultimo = results.ranked.len().saturating_sub(1) as isize;
            *cursor = (*cursor as isize).saturating_add(delta).clamp(0, ultimo) as usize;
        }
        // El cursor de un resultado recursivo vive aparte del normal, así que
        // nadie más pide la vista previa por él: sin esto se quedaba
        // congelada en el primer resultado por mucho que se bajara la lista.
        self.update_preview();
    }

    /// `n` / `N`: la siguiente o anterior coincidencia de la última consulta
    /// aceptada, sin reabrir el buscador. Se recorre la columna en su orden
    /// visible —«siguiente» es la fila de abajo, no la de mejor puntuación— y
    /// se da la vuelta al llegar al extremo.
    pub(super) fn jump_match(&mut self, delta: isize) {
        let Some(consulta) = self.last_query.clone() else { return };
        if consulta.is_empty() || self.filtered.is_empty() {
            return;
        }
        let coincidencias: HashSet<usize> =
            search::filter_local(&self.entries, &consulta).into_iter().collect();
        let total = self.filtered.len() as isize;
        for salto in 1..=total {
            let i = (self.cursor as isize + delta * salto).rem_euclid(total) as usize;
            if self.filtered.get(i).is_some_and(|e| coincidencias.contains(e)) {
                self.set_cursor(i);
                return;
            }
        }
    }
}
