//! Cálculo del peso recursivo de las carpetas en segundo plano.
//!
//! El paralelismo es entre trabajos, no dentro de uno: un grupo pequeño de
//! hilos (cuatro en `App::new`) calcula carpetas distintas a la vez, y cada
//! hilo recorre la suya secuencialmente con [`dir_size`]. Así `dir_size` es
//! una función pura y testeable, y no se satura el disco externo con E/S
//! aleatoria.
//!
//! Este worktree solo contiene la tarea 6: el resto del árbol (navegación,
//! refresco tras operaciones, barra de estado) que va a llamar a la mayoría
//! de esta API todavía no existe aquí, así que casi todo salvo `new` queda
//! sin invocar en este binario aislado. Cada punto sin llamador lleva su
//! propio `#[allow(dead_code)]` con el motivo, en vez de un `allow` de
//! módulo que además taparía código muerto genuino que se añada más
//! adelante en este archivo.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Instant, SystemTime};

use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::event::AppEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeState {
    // `get` construye este valor en un miss de caché, pero `get` en sí no
    // tiene llamador todavía en este worktree (llega con la tarea 8).
    #[allow(dead_code)]
    Pending,
    Computing(u64),
    Done { bytes: u64, approx: bool },
    Partial(u64),
    // Reservada para cuando el productor de errores de las tareas 8-11
    // marque un cálculo como fallido sin resultado parcial aprovechable;
    // `format.rs` ya sabe formatearlo, pero nadie lo construye aún.
    #[allow(dead_code)]
    Failed,
}

impl SizeState {
    /// Solo `Done`.
    // Sin llamador en este worktree; lo usará quien necesite el número
    // crudo en vez del `SizeState` completo (p. ej. ordenar por tamaño).
    #[allow(dead_code)]
    pub fn bytes(self) -> Option<u64> {
        match self {
            SizeState::Done { bytes, .. } => Some(bytes),
            _ => None,
        }
    }
}

struct Job {
    path: PathBuf,
    generation: u64,
}

// Sus campos solo se leen dentro de `get`/`request`/`invalidate`, que
// todavía no tienen llamador en este worktree (tarea 8 lo cablea).
#[allow(dead_code)]
struct CacheEntry {
    state: SizeState,
    mtime: Option<SystemTime>,
}

// Los hilos que arranca `new` sí usan sus propios `Arc::clone` de estos
// campos; lo que no tiene llamador todavía es leerlos de vuelta a través
// de `self` (`request`/`bump_generation`/`get`/`set`/`invalidate`/
// `active_jobs`), que llega con las tareas 8-11.
#[allow(dead_code)]
pub struct SizeService {
    tx_job: Sender<Job>,
    cache: Arc<Mutex<HashMap<PathBuf, CacheEntry>>>,
    queued: Arc<Mutex<HashSet<PathBuf>>>,
    generation: Arc<AtomicU64>,
    active: Arc<AtomicUsize>,
}

fn mtime_of(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

impl SizeService {
    pub fn new(threads: usize, tx: Sender<AppEvent>) -> SizeService {
        let (tx_job, rx_job): (Sender<Job>, Receiver<Job>) = unbounded();
        let cache = Arc::new(Mutex::new(HashMap::new()));
        let queued = Arc::new(Mutex::new(HashSet::new()));
        let generation = Arc::new(AtomicU64::new(0));
        let active = Arc::new(AtomicUsize::new(0));

        for _ in 0..threads.max(1) {
            let rx_job = rx_job.clone();
            let tx = tx.clone();
            let cache = Arc::clone(&cache);
            let queued = Arc::clone(&queued);
            let generation = Arc::clone(&generation);
            let active = Arc::clone(&active);

            thread::spawn(move || {
                while let Ok(job) = rx_job.recv() {
                    // El trabajo pudo quedar obsoleto mientras esperaba en la cola.
                    if generation.load(Ordering::Relaxed) != job.generation {
                        queued.lock().unwrap().remove(&job.path);
                        continue;
                    }
                    active.fetch_add(1, Ordering::Relaxed);

                    let cancel = {
                        let generation = Arc::clone(&generation);
                        let mia = job.generation;
                        move || generation.load(Ordering::Relaxed) != mia
                    };

                    let mut ultimo_reporte = 0u64;
                    let (bytes, approx) = {
                        let tx = tx.clone();
                        let path = job.path.clone();
                        let mut progress = |parcial: u64| {
                            if parcial != ultimo_reporte {
                                ultimo_reporte = parcial;
                                let _ = tx.send(AppEvent::Size {
                                    path: path.clone(),
                                    state: SizeState::Computing(parcial),
                                });
                            }
                        };
                        dir_size(&job.path, &cancel, &mut progress)
                    };

                    let cancelado = generation.load(Ordering::Relaxed) != job.generation;
                    let state = if cancelado {
                        SizeState::Partial(bytes)
                    } else {
                        SizeState::Done { bytes, approx }
                    };

                    cache.lock().unwrap().insert(
                        job.path.clone(),
                        CacheEntry { state, mtime: mtime_of(&job.path) },
                    );
                    queued.lock().unwrap().remove(&job.path);
                    active.fetch_sub(1, Ordering::Relaxed);
                    let _ = tx.send(AppEvent::Size { path: job.path, state });
                }
            });
        }

        SizeService { tx_job, cache, queued, generation, active }
    }

    /// Encola solo lo que hace falta: lo ya calculado y vigente se salta, y lo
    /// que ya está en cola no se duplica.
    // Lo ejercitan los tests de este archivo; sin llamador en el binario
    // todavía — lo tendrá `reload`/navegación en la tarea 8.
    #[allow(dead_code)]
    pub fn request(&self, paths: &[PathBuf]) {
        let generation = self.generation.load(Ordering::Relaxed);
        for path in paths {
            {
                let cache = self.cache.lock().unwrap();
                if let Some(entry) = cache.get(path) {
                    let vigente = entry.mtime == mtime_of(path);
                    if vigente && matches!(entry.state, SizeState::Done { .. }) {
                        continue;
                    }
                }
            }
            if !self.queued.lock().unwrap().insert(path.clone()) {
                continue;
            }
            let _ = self.tx_job.send(Job { path: path.clone(), generation });
        }
    }

    /// Invalida todo el trabajo en vuelo. Se llama al cambiar de directorio
    /// para que un escaneo enorme no siga machacando el disco.
    // Sin llamador ni siquiera en los tests de este archivo; lo disparará
    // la navegación (tarea 8) al cambiar de directorio.
    #[allow(dead_code)]
    pub fn bump_generation(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.queued.lock().unwrap().clear();
    }

    // Lo ejercitan los tests de este archivo; sin llamador en el binario
    // todavía — lo tendrá el renderizado de la lista (tareas 8-9).
    #[allow(dead_code)]
    pub fn get(&self, path: &Path) -> SizeState {
        self.cache
            .lock()
            .unwrap()
            .get(path)
            .map(|e| e.state)
            .unwrap_or(SizeState::Pending)
    }

    // Lo ejercitan los tests de este archivo; sin llamador en el binario
    // todavía — lo tendrá quien precargue resultados conocidos (tarea 8).
    #[allow(dead_code)]
    pub fn set(&self, path: &Path, state: SizeState) {
        self.cache
            .lock()
            .unwrap()
            .insert(path.to_path_buf(), CacheEntry { state, mtime: mtime_of(path) });
    }

    // Lo ejercitan los tests de este archivo; sin llamador en el binario
    // todavía — lo tendrán las operaciones de archivo (tarea 10) tras
    // mover/borrar/copiar, para que el peso de las carpetas afectadas se
    // recalcule en vez de quedarse con un valor obsoleto.
    #[allow(dead_code)]
    pub fn invalidate(&self, path: &Path) {
        let mut cache = self.cache.lock().unwrap();
        cache.remove(path);
        // El peso de los ancestros ya no es válido si cambió un descendiente.
        let mut cursor = path.parent();
        while let Some(p) = cursor {
            cache.remove(p);
            cursor = p.parent();
        }
    }

    // Sin llamador ni siquiera en los tests de este archivo; lo leerá la
    // barra de estado (tarea 11) para mostrar cuántos cálculos siguen en
    // vuelo.
    #[allow(dead_code)]
    pub fn active_jobs(&self) -> usize {
        self.active.load(Ordering::Relaxed)
    }
}

/// Recorre `root` sumando el tamaño lógico de los archivos.
/// Devuelve `(bytes, approx)`; `approx` es true si hubo algo ilegible.
/// Consulta `cancel()` periódicamente y aborta devolviendo lo acumulado.
pub fn dir_size(
    root: &Path,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(u64),
) -> (u64, bool) {
    let mut total = 0u64;
    let mut approx = false;
    let mut stack = vec![root.to_path_buf()];
    let mut contador = 0usize;
    let mut ultimo = Instant::now();

    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            // Sin permiso de lectura: se omite y el total queda marcado.
            approx = true;
            continue;
        };

        for e in rd {
            let Ok(e) = e else {
                approx = true;
                continue;
            };
            // DirEntry::metadata no sigue enlaces: así no hay ciclos.
            let Ok(md) = e.metadata() else {
                approx = true;
                continue;
            };
            if md.file_type().is_symlink() {
                continue;
            }
            if md.is_dir() {
                stack.push(e.path());
            } else {
                total += md.len();
            }

            contador += 1;
            if contador.is_multiple_of(512) {
                if cancel() {
                    return (total, approx);
                }
                if ultimo.elapsed().as_millis() >= 100 {
                    progress(total);
                    ultimo = Instant::now();
                }
            }
        }
    }

    progress(total);
    (total, approx)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::TempDir;
    use super::*;

    fn arbol() -> TempDir {
        let d = TempDir::new().unwrap();
        fs::create_dir_all(d.path().join("a/b")).unwrap();
        fs::write(d.path().join("raiz.bin"), vec![0u8; 1000]).unwrap();
        fs::write(d.path().join("a/uno.bin"), vec![0u8; 2000]).unwrap();
        fs::write(d.path().join("a/b/dos.bin"), vec![0u8; 3000]).unwrap();
        d
    }

    #[test]
    fn suma_el_arbol_completo() {
        let d = arbol();
        let (bytes, approx) = dir_size(d.path(), &|| false, &mut |_| {});
        assert_eq!(bytes, 6000);
        assert!(!approx);
    }

    #[test]
    fn no_sigue_enlaces_simbolicos_y_evita_los_ciclos() {
        let d = arbol();
        // Un enlace al propio directorio colgaría un recorrido que lo siguiera.
        std::os::unix::fs::symlink(d.path(), d.path().join("bucle")).unwrap();
        let (bytes, _) = dir_size(d.path(), &|| false, &mut |_| {});
        assert_eq!(bytes, 6000);
    }

    #[test]
    fn la_cancelacion_aborta_el_recorrido_de_verdad() {
        // El chequeo de cancelación ocurre cada 512 entradas, así que un árbol
        // pequeño no lo alcanza nunca y el test pasaría sin ejercer nada.
        let d = TempDir::new().unwrap();
        for i in 0..1200 {
            fs::write(d.path().join(format!("f{i:04}.bin")), vec![0u8; 1000]).unwrap();
        }

        let (completo, _) = dir_size(d.path(), &|| false, &mut |_| {});
        assert_eq!(completo, 1_200_000);

        let (parcial, _) = dir_size(d.path(), &|| true, &mut |_| {});
        assert!(parcial < completo, "cancelar tiene que truncar el recorrido");
        assert_eq!(parcial, 512_000, "aborta en el primer chequeo, a las 512 entradas");
    }

    #[test]
    fn reporta_progreso_al_menos_una_vez() {
        let d = arbol();
        let mut avisos = 0;
        dir_size(d.path(), &|| false, &mut |_| avisos += 1);
        assert!(avisos >= 1);
    }

    #[test]
    // El anidado if-let / if es el de la tarea tal cual; clippy preferiría
    // fusionarlos con un `&&`, pero eso reescribiría el test dado en el brief.
    #[allow(clippy::collapsible_if)]
    fn el_servicio_calcula_y_cachea() {
        let d = arbol();
        let (tx, rx) = crossbeam_channel::unbounded();
        let svc = SizeService::new(2, tx);
        svc.request(&[d.path().join("a")]);

        // Esperamos al Done sin dormir a ciegas.
        let esperado = d.path().join("a");
        let mut visto = None;
        for _ in 0..200 {
            if let Ok(crate::event::AppEvent::Size { path, state }) =
                rx.recv_timeout(std::time::Duration::from_millis(50))
            {
                if path == esperado && matches!(state, SizeState::Done { .. }) {
                    visto = Some(state);
                    break;
                }
            }
        }
        assert_eq!(visto, Some(SizeState::Done { bytes: 5000, approx: false }));
        assert_eq!(svc.get(&esperado), SizeState::Done { bytes: 5000, approx: false });
    }

    #[test]
    fn invalidar_borra_la_entrada_y_sus_ancestros() {
        let (tx, _rx) = crossbeam_channel::unbounded();
        let svc = SizeService::new(1, tx);
        let raiz = std::path::PathBuf::from("/tmp/x");
        let hoja = std::path::PathBuf::from("/tmp/x/y/z");
        svc.set(&raiz, SizeState::Done { bytes: 1, approx: false });
        svc.set(&hoja, SizeState::Done { bytes: 2, approx: false });
        svc.invalidate(&hoja);
        assert_eq!(svc.get(&hoja), SizeState::Pending);
        assert_eq!(svc.get(&raiz), SizeState::Pending, "el ancestro también se invalida");
    }
}
