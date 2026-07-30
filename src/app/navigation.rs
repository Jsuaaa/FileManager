// --- Navegación -------------------------------------------------------------
//
// Dónde está el cursor y qué se ve en la columna central: moverse, entrar y
// salir de carpetas, releer el listado y reordenarlo. El cursor se ancla
// siempre al path y no al índice, que es lo que le permite sobrevivir a que
// la lista se reordene bajo él.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::config::SIZE_MARGIN;
use crate::fs::entry::Entry;
use crate::fs::format;
use crate::fs::listing;

use super::App;
use super::state::{Mode, Severity};
use super::text::{motivo_de, nombre_de};

// El cursor, el cambio de carpeta y la relectura del listado.
impl App {
    pub fn selected(&self) -> Option<&Entry> {
        self.filtered.get(self.cursor).and_then(|i| self.entries.get(*i))
    }

    /// La ruta que hay que previsualizar. Casi siempre es `selected()`, pero
    /// una búsqueda recursiva resalta un resultado de `results.ranked` con un
    /// cursor propio que no toca `filtered`/`cursor`: sin este desvío, la
    /// vista previa seguiría leyendo el listado normal —congelada en lo que
    /// hubiera antes de abrir el buscador— mientras se navegan los resultados.
    pub fn focused_path(&self) -> Option<PathBuf> {
        if let Mode::Search { query, results, cursor } = &self.mode
            && query.is_recursive()
        {
            return results.ranked.get(*cursor).cloned();
        }
        self.selected().map(|e| e.path.clone())
    }

    /// Marcados, o el del cursor si no hay marcas.
    pub fn targets(&self) -> Vec<PathBuf> {
        if self.marks.is_empty() {
            self.selected().map(|e| vec![e.path.clone()]).unwrap_or_default()
        } else {
            let mut v: Vec<PathBuf> = self.marks.iter().cloned().collect();
            v.sort();
            v
        }
    }

    pub fn move_cursor(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            self.cursor = 0;
            return;
        }
        let ultimo = (self.filtered.len() - 1) as isize;
        let destino = (self.cursor as isize).saturating_add(delta).clamp(0, ultimo);
        self.set_cursor(destino as usize);
    }

    pub fn enter(&mut self) {
        let Some(e) = self.selected() else { return };
        let (path, nombre, es_dir) = (e.path.clone(), e.name.clone(), e.is_dir());
        if es_dir {
            // Las marcas las limpia `goto`: cambiar de directorio es lo único
            // que las invalida. Abrir un archivo con la aplicación de macOS no
            // cambia de directorio, así que la rama de abajo no las toca.
            self.goto(path);
        } else if self.open_files
            && let Err(err) = open::that(&path)
        {
            self.toast(format!("Could not open \"{nombre}\": {err}"), Severity::Warn);
        }
    }

    pub fn leave(&mut self) {
        // El padre de una ruta relativa de un solo componente (`fm .`) es la
        // ruta vacía, que no es un directorio: sin el filtro, salir dejaría la
        // aplicación en un listado vacío del que ya no se puede volver.
        let padre = self.cwd.parent().filter(|p| !p.as_os_str().is_empty());
        let Some(padre) = padre.map(PathBuf::from) else { return };
        let desde = self.cwd.clone();
        self.goto(padre);
        // El cursor queda sobre la carpeta de la que se acaba de salir.
        if self.select_path(&desde) {
            self.update_preview();
            self.request_visible_sizes();
        }
    }

    pub fn goto(&mut self, dir: PathBuf) {
        // Cancela los escaneos en vuelo del directorio que abandonamos.
        self.sizes.bump_generation();
        self.marks.clear();
        self.last_query = None;
        self.cwd = dir;
        self.reload();
    }

    /// El ascenso automático de la spec §11: si `cwd` ya no existe, sube al
    /// primer ancestro que sí, y lo dice. Sin esto, una carpeta borrada desde
    /// fuera dejaba una columna vacía, sin mensaje, y la única salida era
    /// adivinar que había que pulsar `h`.
    fn ascend_if_gone(&mut self) {
        if self.cwd.is_dir() {
            return;
        }
        let desaparecido = nombre_de(&self.cwd);
        let mut cursor = self.cwd.parent().map(Path::to_path_buf);
        while let Some(p) = cursor {
            // El padre de una ruta relativa de un solo componente es la ruta
            // vacía: ahí ya no hay a dónde subir (mismo caso que en `leave`).
            if p.as_os_str().is_empty() {
                return;
            }
            if p.is_dir() {
                // Se cambia de directorio, con todo lo que eso implica: lo
                // marcado y la consulta eran de una carpeta que ya no está, y
                // los escaneos en vuelo tampoco valen para nada.
                self.sizes.bump_generation();
                self.marks.clear();
                self.last_query = None;
                self.cwd = p;
                self.toast(
                    format!(
                        "\"{desaparecido}\" no longer exists · moving up to {}",
                        format::tilde(&self.cwd)
                    ),
                    Severity::Warn,
                );
                return;
            }
            cursor = p.parent().map(Path::to_path_buf);
        }
    }

    /// Relee `cwd` y el padre, reconstruye el filtro y pide los pesos visibles.
    pub fn reload(&mut self) {
        let anterior = self.selected().map(|e| e.path.clone());
        // Spec §11: si `cwd` ha dejado de existir bajo los pies —lo borran
        // desde otra terminal, se desmonta el volumen— se sube sola al primer
        // ancestro que siga estando. Antes de leer, para leer ya el bueno.
        self.ascend_if_gone();
        // Un directorio ilegible es un caso normal, no un fallo. Pero tampoco
        // es una carpeta vacía, y así se veía: el motivo se guarda para que la
        // columna central lo pueda decir (spec §11).
        let listado = listing::read_dir(&self.cwd, &self.opts);
        self.listing_error = listado.as_ref().err().map(motivo_de);
        self.entries = listado.unwrap_or_default();
        self.filtered = (0..self.entries.len()).collect();
        // `read_dir` ordena sin saber de pesos —le pasa `|_| None`, porque no
        // conoce la caché—, así que con la ordenación por peso puesta deja el
        // listado en orden alfabético aunque los pesos ya estén calculados. Y
        // nadie lo arreglaba después: `SizeService::request` se salta lo ya
        // cacheado, así que tampoco llegaba un `AppEvent::Size` que disparara
        // un reordenado. Se reordena aquí, contra la caché, en cuanto se relee.
        // `filtered` es la identidad en este punto, así que sus índices siguen
        // valiendo; el cursor se vuelve a anclar por path unas líneas más abajo.
        listing::sort_entries(&mut self.entries, &self.opts, |p| self.sizes.get(p).bytes());

        self.parent_entries = match self.cwd.parent() {
            Some(p) => listing::read_dir(p, &self.opts).unwrap_or_default(),
            None => Vec::new(),
        };
        // La columna del padre se ordena con el mismo criterio y la misma
        // caché: si no, enseñaría un orden distinto del que tendrá esa misma
        // carpeta en cuanto se entre en ella.
        listing::sort_entries(&mut self.parent_entries, &self.opts, |p| self.sizes.get(p).bytes());
        self.parent_cursor = self
            .parent_entries
            .iter()
            .position(|e| e.path == self.cwd)
            .unwrap_or(0);

        // El cursor se ancla al path, no al índice: así reordenar por peso no
        // lo hace saltar de elemento.
        self.cursor = anterior
            .and_then(|p| self.filtered.iter().position(|i| self.entries[*i].path == p))
            .unwrap_or(0);
        self.clamp_cursor();
        self.update_preview();
        self.request_visible_sizes();
    }

    /// Solo se piden los pesos de lo que se ve, más un margen. Entrar en una
    /// carpeta con quinientas subcarpetas no debe lanzar quinientos escaneos.
    pub fn request_visible_sizes(&mut self) {
        let inicio = self.cursor.saturating_sub(SIZE_MARGIN);
        let fin = (self.cursor + self.viewport + SIZE_MARGIN).min(self.filtered.len());
        let pendientes: Vec<PathBuf> = self.filtered[inicio.min(fin)..fin]
            .iter()
            .map(|i| &self.entries[*i])
            .filter(|e| e.is_dir())
            .map(|e| e.path.clone())
            .collect();
        self.sizes.request(&pendientes);
    }

    /// Reordena con el criterio actual dejando el cursor sobre el mismo
    /// elemento: la lista se reorganiza bajo el cursor, no al revés.
    pub(super) fn resort(&mut self) {
        let anterior = self.selected().map(|e| e.path.clone());
        // Con un filtro de búsqueda activo, `filtered` es un subconjunto: se
        // guarda por path, porque reordenar `entries` invalida los índices, y
        // se vuelve a tender sobre el orden nuevo. Sin él, `s` con un filtro
        // puesto lo borraría, y basta con que llegue un peso tarde —el evento
        // `Size` reordena— para perderlo sin haber tocado ninguna tecla.
        let visibles: Option<HashSet<PathBuf>> =
            self.filter_active().then(|| self.visible_paths().into_iter().collect());

        listing::sort_entries(&mut self.entries, &self.opts, |p| self.sizes.get(p).bytes());

        let todos = 0..self.entries.len();
        self.filtered = match &visibles {
            Some(paths) => todos.filter(|i| paths.contains(&self.entries[*i].path)).collect(),
            None => todos.collect(),
        };
        if let Some(p) = anterior {
            self.select_path(&p);
        }
        self.clamp_cursor();
        self.update_preview();
        self.request_visible_sizes();
    }

    /// `true` si la columna central no es el listado completo en su orden
    /// natural, es decir: hay un filtro de búsqueda puesto.
    fn filter_active(&self) -> bool {
        self.filtered.iter().copied().ne(0..self.entries.len())
    }

    /// Los paths de la columna central, en el orden en que se ven. Es la
    /// forma estable de guardarla: los índices dejan de valer en cuanto
    /// `entries` se reordena.
    pub(super) fn visible_paths(&self) -> Vec<PathBuf> {
        self.filtered.iter().filter_map(|i| self.entries.get(*i)).map(|e| e.path.clone()).collect()
    }

    /// Pone el cursor sobre `path` si sigue visible. Devuelve si lo encontró.
    pub(super) fn select_path(&mut self, path: &Path) -> bool {
        let encontrado = self
            .filtered
            .iter()
            .position(|i| self.entries.get(*i).is_some_and(|e| e.path == path));
        if let Some(i) = encontrado {
            self.cursor = i;
        }
        encontrado.is_some()
    }

    pub(super) fn set_cursor(&mut self, i: usize) {
        self.cursor = i;
        self.clamp_cursor();
        self.update_preview();
        self.request_visible_sizes();
    }

    pub(super) fn clamp_cursor(&mut self) {
        let ultimo = self.filtered.len().saturating_sub(1);
        if self.cursor > ultimo {
            self.cursor = ultimo;
        }
    }

    pub(super) fn mark_all(&mut self) {
        for i in &self.filtered {
            if let Some(e) = self.entries.get(*i) {
                self.marks.insert(e.path.clone());
            }
        }
    }

    /// Pide recalcular la vista previa del elemento bajo el cursor. No la
    /// calcula al instante: solo marca el momento de la petición, y es
    /// `on_event` quien la resuelve de verdad tras `PREVIEW_DEBOUNCE` sin
    /// que llegue una petición más reciente.
    pub(super) fn update_preview(&mut self) {
        self.preview_pending_since = Some(Instant::now());
    }
}
