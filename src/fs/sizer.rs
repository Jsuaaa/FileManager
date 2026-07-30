//! Cálculo del peso recursivo de las carpetas en segundo plano.
//!
//! El paralelismo es entre trabajos, no dentro de uno: un grupo pequeño de
//! hilos (cuatro, `config::SIZE_WORKERS`) calcula carpetas distintas a la
//! vez, y cada hilo recorre la suya secuencialmente con [`dir_size`]. Así
//! `dir_size` es una función pura y testeable, y no se satura el disco
//! externo con E/S aleatoria.
//!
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
    Pending,
    Computing(u64),
    Done { bytes: u64, approx: bool },
    Partial(u64),
    // Un cálculo fallido sin resultado parcial aprovechable. `format.rs` ya
    // sabe pintarlo («—»), pero hoy nadie lo construye: `dir_size` degrada a
    // `Done { approx: true }` en vez de rendirse.
    Failed,
}

impl SizeState {
    /// Solo `Done`.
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

struct CacheEntry {
    state: SizeState,
    mtime: Option<SystemTime>,
}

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

/// Guarda `state` en la caché salvo cuando hacerlo sería perder información:
/// un estado sin bytes definitivos —`Partial`, `Computing`…— no reemplaza a un
/// `Done` que todavía vale. Devuelve si llegó a escribir.
///
/// Es lo único que separa a un worker rezagado del peso ya calculado de una
/// carpeta. Tras `bump_generation` la cola se vacía, así que la misma ruta
/// puede volver a pedirse y terminar en otro hilo mientras el primero sigue
/// recorriéndola; el primero despertaba luego, se veía cancelado y dejaba su
/// parcial encima del resultado bueno, y la carpeta se quedaba enseñando
/// «>890 MB» hasta que algo la invalidara.
///
/// La condición mira también el mtime a propósito: la regla protege lo que
/// sigue siendo válido, no lo caducado. Si la carpeta cambió desde que se
/// calculó, el progreso de su recálculo sí tiene que poder verse.
fn guardar(cache: &Mutex<HashMap<PathBuf, CacheEntry>>, path: &Path, state: SizeState) -> bool {
    let mtime = mtime_of(path);
    let mut cache = cache.lock().unwrap();
    if state.bytes().is_none()
        && let Some(previo) = cache.get(path)
        && previo.state.bytes().is_some()
        && previo.mtime == mtime
    {
        return false;
    }
    cache.insert(path.to_path_buf(), CacheEntry { state, mtime });
    true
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

                    let escrito = guardar(&cache, &job.path, state);
                    queued.lock().unwrap().remove(&job.path);
                    active.fetch_sub(1, Ordering::Relaxed);
                    // Lo que no se guarda tampoco se anuncia: `App` refleja en
                    // la caché cada `AppEvent::Size` que recibe, así que
                    // mandarlo volvería a meter por la puerta de atrás justo
                    // el parcial que se acaba de descartar.
                    if escrito {
                        let _ = tx.send(AppEvent::Size { path: job.path, state });
                    }
                }
            });
        }

        SizeService { tx_job, cache, queued, generation, active }
    }

    /// Encola solo lo que hace falta: lo ya calculado y vigente se salta, y lo
    /// que ya está en cola no se duplica.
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
    pub fn bump_generation(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.queued.lock().unwrap().clear();
    }

    pub fn get(&self, path: &Path) -> SizeState {
        self.cache
            .lock()
            .unwrap()
            .get(path)
            .map(|e| e.state)
            .unwrap_or(SizeState::Pending)
    }

    /// Los workers solo cachean el resultado final; el progreso parcial que
    /// llega por `AppEvent::Size` lo guarda aquí el bucle de la aplicación.
    /// Rige la misma regla que para los workers (ver [`guardar`]): un estado
    /// sin bytes definitivos no reemplaza a un `Done` que sigue valiendo.
    pub fn set(&self, path: &Path, state: SizeState) {
        guardar(&self.cache, path, state);
    }

    /// Lo llama `R` (refrescar) y, tras mover/borrar/copiar, las operaciones
    /// de archivo (tarea 14), para que el peso de las carpetas afectadas se
    /// recalcule en vez de quedarse con un valor obsoleto.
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

    /// Sin llamador todavía: lo leerá la barra de estado (tarea 11) para
    /// mostrar cuántos cálculos siguen en vuelo.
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

    /// Un worker al que le cambiaron la generación por debajo termina su
    /// recorrido a medias y se dispone a guardar un `Partial`. Para entonces
    /// la misma carpeta puede haberse vuelto a encolar y haber terminado en
    /// otro hilo: su parcial no puede pisar el resultado bueno, o la carpeta
    /// se queda enseñando «>890 MB» hasta que algo la invalide.
    #[test]
    fn un_worker_cancelado_no_pisa_el_resultado_ya_terminado() {
        // Bastantes archivos para que el recorrido siga en marcha mientras el
        // test hace su parte: con un árbol pequeño terminaría antes y no
        // habría carrera que ejercer.
        let d = TempDir::new().unwrap();
        for i in 0..20_000 {
            fs::write(d.path().join(format!("f{i:05}")), b"x").unwrap();
        }
        let (tx, _rx) = crossbeam_channel::unbounded();
        let svc = SizeService::new(1, tx);
        let raiz = d.path().to_path_buf();

        svc.request(std::slice::from_ref(&raiz));
        // Hasta que el worker no está dentro del recorrido no hay nada que
        // adelantar: `active_jobs` sube justo antes de empezar a recorrer.
        let arranque = Instant::now();
        while svc.active_jobs() == 0 {
            assert!(arranque.elapsed() < std::time::Duration::from_secs(5), "el worker no arrancó");
            thread::sleep(std::time::Duration::from_millis(1));
        }

        // Lo que haría la aplicación con el `Done` fresco de un segundo
        // worker, mientras el primero sigue recorriendo…
        svc.set(&raiz, SizeState::Done { bytes: 4_242, approx: false });
        // …y lo que deja obsoleto al primero.
        svc.bump_generation();

        let fin = Instant::now();
        while svc.active_jobs() > 0 {
            assert!(fin.elapsed() < std::time::Duration::from_secs(10), "el worker no terminó");
            thread::sleep(std::time::Duration::from_millis(1));
        }

        assert_eq!(
            svc.get(&raiz),
            SizeState::Done { bytes: 4_242, approx: false },
            "el parcial del worker cancelado no puede pisar el resultado bueno"
        );
    }

    /// La misma regla, sin carrera: lo que no trae bytes definitivos no
    /// reemplaza a lo que sí. Vale para el parcial de un worker rezagado y
    /// para el progreso que `App` refleja en la caché.
    #[test]
    fn ni_un_parcial_ni_un_progreso_reemplazan_a_un_resultado_valido() {
        let d = TempDir::new().unwrap();
        let (tx, _rx) = crossbeam_channel::unbounded();
        let svc = SizeService::new(1, tx);
        let p = d.path().to_path_buf();

        svc.set(&p, SizeState::Done { bytes: 1_000, approx: false });
        svc.set(&p, SizeState::Partial(7));
        assert_eq!(svc.get(&p), SizeState::Done { bytes: 1_000, approx: false });
        svc.set(&p, SizeState::Computing(7));
        assert_eq!(svc.get(&p), SizeState::Done { bytes: 1_000, approx: false });

        // Pero un resultado nuevo sí manda sobre el viejo.
        svc.set(&p, SizeState::Done { bytes: 2_000, approx: false });
        assert_eq!(svc.get(&p), SizeState::Done { bytes: 2_000, approx: false });
    }

    /// El contrapeso: la regla protege lo válido, no lo caducado. Si la
    /// carpeta cambió desde que se calculó, el progreso del recálculo tiene
    /// que poder verse.
    #[test]
    fn un_progreso_si_reemplaza_a_un_resultado_ya_caducado() {
        let d = TempDir::new().unwrap();
        let (tx, _rx) = crossbeam_channel::unbounded();
        let svc = SizeService::new(1, tx);
        let p = d.path().to_path_buf();

        svc.set(&p, SizeState::Done { bytes: 1_000, approx: false });
        // Tocar la carpeta mueve su mtime: lo cacheado deja de valer.
        thread::sleep(std::time::Duration::from_millis(20));
        fs::write(p.join("nuevo.bin"), b"x").unwrap();
        assert_ne!(mtime_of(&p), None);

        svc.set(&p, SizeState::Computing(7));
        assert_eq!(
            svc.get(&p),
            SizeState::Computing(7),
            "un peso caducado no puede blindarse contra el recálculo"
        );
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
