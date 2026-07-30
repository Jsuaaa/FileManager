//! Búsqueda difusa: filtro de la carpeta actual y recorrido recursivo.
//!
//! Una sola tecla, `/`. Sin `*` inicial filtra la carpeta que se está
//! mirando (en memoria, al instante); con `*` inicial recorre todo el
//! subárbol una única vez por sesión de búsqueda y re-puntúa en memoria
//! lo ya recogido conforme el usuario sigue escribiendo (modelo fzf).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use ignore::{WalkBuilder, WalkState};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use crate::event::AppEvent;
use crate::fs::entry::Entry;

pub const SEARCH_PATH_LIMIT: usize = 200_000;

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub raw: String,
}

impl Query {
    pub fn new(raw: impl Into<String>) -> Query {
        Query { raw: raw.into() }
    }

    /// El prefijo `*` es la regla acordada: sin él se filtra la carpeta actual,
    /// con él se recorre todo el subárbol.
    pub fn is_recursive(&self) -> bool {
        self.raw.starts_with('*')
    }

    pub fn pattern(&self) -> &str {
        self.raw.strip_prefix('*').unwrap_or(&self.raw)
    }

    pub fn is_empty(&self) -> bool {
        self.pattern().is_empty()
    }
}

fn puntuar(candidatos: impl Iterator<Item = (usize, String)>, pattern: &str) -> Vec<(usize, u32)> {
    let mut matcher = Matcher::new(Config::DEFAULT);
    let pat = Pattern::parse(pattern, CaseMatching::Smart, Normalization::Smart);
    let mut buf = Vec::new();
    let mut scored: Vec<(usize, u32)> = candidatos
        .filter_map(|(i, texto)| {
            pat.score(Utf32Str::new(&texto, &mut buf), &mut matcher).map(|s| (i, s))
        })
        .collect();
    // A igual puntuación, el orden original manda: así el listado no baila.
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    scored
}

pub fn filter_local(entries: &[Entry], pattern: &str) -> Vec<usize> {
    if pattern.is_empty() {
        return (0..entries.len()).collect();
    }
    let candidatos = entries.iter().enumerate().map(|(i, e)| (i, e.name.clone()));
    puntuar(candidatos, pattern).into_iter().map(|(i, _)| i).collect()
}

pub fn rank_paths(paths: &[PathBuf], root: &Path, pattern: &str, limit: usize) -> Vec<PathBuf> {
    if pattern.is_empty() {
        return paths.iter().take(limit).cloned().collect();
    }
    let candidatos = paths.iter().enumerate().map(|(i, p)| {
        let rel = p.strip_prefix(root).unwrap_or(p);
        (i, rel.to_string_lossy().to_string())
    });
    puntuar(candidatos, pattern)
        .into_iter()
        .take(limit)
        .map(|(i, _)| paths[i].clone())
        .collect()
}

pub struct RecursiveSearch {
    // La bandera que el recorrido paralelo consulta para abortar.
    cancelled: Arc<AtomicBool>,
}

impl RecursiveSearch {
    pub fn start(root: PathBuf, show_hidden: bool, tx: Sender<AppEvent>) -> RecursiveSearch {
        RecursiveSearch::start_with_limit(root, show_hidden, SEARCH_PATH_LIMIT, tx)
    }

    /// Igual que [`RecursiveSearch::start`] pero con el tope de rutas puesto a
    /// mano. Existe para poder ejercer de verdad el corte por límite: con las
    /// 200 000 rutas de serie haría falta un árbol de 200 000 archivos, y un
    /// aviso que solo se puede comprobar a ojo es un aviso sin comprobar —que
    /// es exactamente como se coló el defecto que esto cierra.
    pub fn start_with_limit(
        root: PathBuf,
        show_hidden: bool,
        limit: usize,
        tx: Sender<AppEvent>,
    ) -> RecursiveSearch {
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancelled);

        // La levanta el recorrido cuando topa con el tope de rutas, y viaja
        // con cada lote: el aviso de la cabecera es un hecho que el recorrido
        // reporta, no algo que la aplicación pueda deducir contando lo que le
        // llega —parar *al* llegar al tope significa que la cuenta nunca lo
        // supera, y así el aviso era inalcanzable—.
        let truncado = Arc::new(AtomicBool::new(false));

        thread::spawn(move || {
            let contador = Arc::new(AtomicUsize::new(0));
            let (tx_path, rx_path) = crossbeam_channel::unbounded::<PathBuf>();

            let recolector = {
                let tx = tx.clone();
                let flag = Arc::clone(&flag);
                let truncado = Arc::clone(&truncado);
                thread::spawn(move || {
                    let mut lote = Vec::with_capacity(2048);
                    let mut ultimo = Instant::now();
                    for p in rx_path.iter() {
                        lote.push(p);
                        if lote.len() >= 2048 || ultimo.elapsed() >= Duration::from_millis(100) {
                            let paths = std::mem::take(&mut lote);
                            ultimo = Instant::now();
                            let batch = AppEvent::SearchBatch {
                                paths,
                                done: false,
                                truncated: truncado.load(Ordering::Relaxed),
                            };
                            if tx.send(batch).is_err() {
                                return;
                            }
                        }
                    }
                    let _ = tx.send(AppEvent::SearchBatch {
                        paths: lote,
                        done: !flag.load(Ordering::Relaxed),
                        truncated: truncado.load(Ordering::Relaxed),
                    });
                })
            };

            let mut builder = WalkBuilder::new(&root);
            builder
                .hidden(!show_hidden)
                // Un gestor de archivos debe encontrar todo lo que existe en
                // disco: .gitignore no tiene voto aquí.
                .git_ignore(false)
                .git_exclude(false)
                .git_global(false)
                .ignore(false)
                .parents(false)
                .follow_links(false)
                .filter_entry(|e| e.file_name() != ".git")
                .threads(4);

            builder.build_parallel().run(|| {
                let tx_path = tx_path.clone();
                let flag = Arc::clone(&flag);
                let contador = Arc::clone(&contador);
                let truncado = Arc::clone(&truncado);
                Box::new(move |entry| {
                    if flag.load(Ordering::Relaxed) {
                        return WalkState::Quit;
                    }
                    // Lo que no se manda no gasta cupo: contar también la raíz
                    // —que nunca se envía, es la carpeta desde la que se
                    // busca— dejaba el tope en una ruta menos de las pedidas.
                    let Ok(entry) = entry else { return WalkState::Continue };
                    if entry.depth() == 0 {
                        return WalkState::Continue;
                    }
                    if contador.fetch_add(1, Ordering::Relaxed) >= limit {
                        truncado.store(true, Ordering::Relaxed);
                        return WalkState::Quit;
                    }
                    if tx_path.send(entry.into_path()).is_err() {
                        return WalkState::Quit;
                    }
                    WalkState::Continue
                })
            });

            drop(tx_path);
            let _ = recolector.join();
        });

        RecursiveSearch { cancelled }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Drop for RecursiveSearch {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use tempfile::TempDir;
    use super::*;
    use crate::fs::entry::Entry;
    use crate::fs::listing::{ListOptions, read_dir};

    #[test]
    fn el_asterisco_inicial_marca_la_busqueda_recursiva() {
        let local = Query::new("carg");
        assert!(!local.is_recursive());
        assert_eq!(local.pattern(), "carg");

        let global = Query::new("*carg");
        assert!(global.is_recursive());
        assert_eq!(global.pattern(), "carg");

        assert!(Query::new("*").is_empty());
        assert!(Query::new("").is_empty());
    }

    fn entradas(d: &TempDir) -> Vec<Entry> {
        for n in ["Cargo.toml", "Cargo.lock", "README.md", "carga.rs"] {
            fs::write(d.path().join(n), b"x").unwrap();
        }
        read_dir(d.path(), &ListOptions::default()).unwrap()
    }

    #[test]
    fn el_filtro_local_puntua_y_descarta() {
        let d = TempDir::new().unwrap();
        let v = entradas(&d);
        let idx = filter_local(&v, "carg");
        let nombres: Vec<&str> = idx.iter().map(|i| v[*i].name.as_str()).collect();
        assert!(nombres.contains(&"Cargo.toml"));
        assert!(nombres.contains(&"carga.rs"));
        assert!(!nombres.contains(&"README.md"));
    }

    #[test]
    fn el_patron_vacio_no_filtra_nada() {
        let d = TempDir::new().unwrap();
        let v = entradas(&d);
        assert_eq!(filter_local(&v, "").len(), v.len());
    }

    #[test]
    fn rank_paths_ordena_por_puntuacion_y_respeta_el_limite() {
        let raiz = PathBuf::from("/r");
        let paths = vec![
            raiz.join("src/carga.rs"),
            raiz.join("README.md"),
            raiz.join("Cargo.toml"),
        ];
        let out = rank_paths(&paths, &raiz, "carg", 10);
        assert_eq!(out.len(), 2);
        assert!(!out.contains(&raiz.join("README.md")));

        let recortado = rank_paths(&paths, &raiz, "carg", 1);
        assert_eq!(recortado.len(), 1);
    }

    #[test]
    fn el_recorrido_recursivo_encuentra_lo_que_esta_en_subcarpetas() {
        let d = TempDir::new().unwrap();
        fs::create_dir_all(d.path().join("uno/dos")).unwrap();
        fs::write(d.path().join("uno/dos/perdido.txt"), b"x").unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        let _s = RecursiveSearch::start(d.path().to_path_buf(), false, tx);

        let mut todas: Vec<PathBuf> = Vec::new();
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(crate::event::AppEvent::SearchBatch { paths, done, .. }) => {
                    todas.extend(paths);
                    if done {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => panic!("el recorrido no terminó"),
            }
        }
        assert!(todas.iter().any(|p| p.ends_with("perdido.txt")));
    }

    /// Recoge todo lo que suelte un recorrido hasta que se dé por terminado,
    /// junto con lo que diga sobre haber topado con el tope de rutas.
    fn recoger(rx: &crossbeam_channel::Receiver<AppEvent>) -> (Vec<PathBuf>, bool) {
        let mut todas = Vec::new();
        let mut truncado = false;
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(AppEvent::SearchBatch { paths, done, truncated }) => {
                    todas.extend(paths);
                    truncado |= truncated;
                    if done {
                        return (todas, truncado);
                    }
                }
                Ok(_) => {}
                Err(_) => panic!("el recorrido no terminó"),
            }
        }
    }

    /// El tope de rutas se ejerce con un límite pequeño inyectado: con las
    /// 200 000 de serie no se podría comprobar en un test, y un corte que
    /// nadie comprueba es exactamente donde se escondía el defecto.
    #[test]
    fn el_recorrido_se_corta_al_llegar_al_tope_de_rutas() {
        let d = TempDir::new().unwrap();
        for i in 0..10 {
            fs::write(d.path().join(format!("f{i}.txt")), b"x").unwrap();
        }
        let (tx, rx) = crossbeam_channel::unbounded();
        let _s = RecursiveSearch::start_with_limit(d.path().to_path_buf(), false, 4, tx);

        let (todas, truncado) = recoger(&rx);
        assert_eq!(todas.len(), 4, "se entregan exactamente las rutas del tope: {todas:?}");
        assert!(truncado, "y el recorrido dice que se cortó, en vez de dejarlo a deducir");
    }

    /// El contrapunto: sin corte no hay aviso. Sin esto, una bandera puesta
    /// siempre a `true` pasaría el test de arriba tan campante.
    #[test]
    fn un_recorrido_que_cabe_entero_no_avisa_de_ningun_corte() {
        let d = TempDir::new().unwrap();
        for i in 0..3 {
            fs::write(d.path().join(format!("f{i}.txt")), b"x").unwrap();
        }
        let (tx, rx) = crossbeam_channel::unbounded();
        let _s = RecursiveSearch::start_with_limit(d.path().to_path_buf(), false, 50, tx);

        let (todas, truncado) = recoger(&rx);
        assert_eq!(todas.len(), 3);
        assert!(!truncado, "no se cortó nada: no hay nada que avisar");
    }

    #[test]
    fn encuentra_lo_que_gitignore_escondería_pero_no_entra_en_git() {
        let d = TempDir::new().unwrap();
        fs::write(d.path().join(".gitignore"), "target/\nsecreto.txt\n").unwrap();
        fs::create_dir_all(d.path().join("target")).unwrap();
        fs::write(d.path().join("target/build.o"), b"x").unwrap();
        fs::create_dir_all(d.path().join("node_modules/pkg")).unwrap();
        fs::write(d.path().join("node_modules/pkg/index.js"), b"x").unwrap();
        fs::write(d.path().join("secreto.txt"), b"x").unwrap();
        fs::create_dir_all(d.path().join(".git/objects")).unwrap();
        fs::write(d.path().join(".git/objects/abc"), b"x").unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        let _s = RecursiveSearch::start(d.path().to_path_buf(), true, tx);

        let mut todas: Vec<PathBuf> = Vec::new();
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(crate::event::AppEvent::SearchBatch { paths, done, .. }) => {
                    todas.extend(paths);
                    if done {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => panic!("el recorrido no terminó"),
            }
        }

        let tiene = |s: &str| todas.iter().any(|p| p.to_string_lossy().contains(s));
        // Un gestor de archivos enseña lo que hay en disco, diga lo que diga .gitignore.
        assert!(tiene("target/build.o"), "target/ está en .gitignore y aun así debe encontrarse");
        assert!(tiene("secreto.txt"), "un archivo ignorado por git debe encontrarse");
        assert!(tiene("node_modules/pkg/index.js"), "node_modules debe encontrarse");
        // El contenido de .git sí se omite, a propósito: es ruido.
        assert!(!tiene(".git/objects"), "el contenido de .git se omite");
    }
}
