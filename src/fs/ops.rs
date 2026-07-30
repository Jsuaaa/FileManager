//! Operaciones sobre archivos: renombrar, mover, papelera y borrado.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum OpError {
    #[error("\"{0}\" already exists")]
    AlreadyExists(PathBuf),
    /// Los dos nombres son enlaces duros al mismo inodo. Se guardan los
    /// nombres y no las rutas completas porque un renombrado ocurre siempre
    /// dentro de la misma carpeta: el directorio, repetido dos veces, solo
    /// alargaría un aviso que se lee en una línea de la barra de estado.
    #[error("\"{from}\" and \"{to}\" are the same file: both names point to the same content")]
    SameFile { from: String, to: String },
    #[error("cannot move a folder into itself")]
    IntoOwnDescendant,
    #[error("\"{0}\" is already in the destination folder")]
    AlreadyInDestination(PathBuf),
    #[error("does not exist: {0}")]
    NotFound(PathBuf),
    #[error("invalid name: \"{0}\"")]
    InvalidName(String),
    #[error(
        "could not copy to \"{destination}\": {cause}; the half-finished copy left in the destination has been removed and the original is intact"
    )]
    PartialCopyRemoved { destination: PathBuf, cause: String },
    #[error(
        "could not copy to \"{destination}\": {cause}; a half-finished copy is left in the destination and could not be removed ({cleanup}); the original is intact"
    )]
    PartialCopyLeft { destination: PathBuf, cause: String, cleanup: String },
    /// El desenlace más confuso de un movimiento entre volúmenes: la copia
    /// terminó entera y lo que falló fue borrar el original. El resultado no
    /// es un movimiento ni es un fallo: es una copia, y hay que decirlo,
    /// porque de un error de `unlink` a secas nadie deduce si su archivo se
    /// movió, se copió o se perdió. (El campo no se llama `source`: thiserror
    /// reserva ese nombre para la causa encadenada del error.)
    #[error(
        "\"{origin}\" was copied to \"{destination}\" in full, but the original could not be removed ({cause}): nothing has been lost, there is a complete copy in each place"
    )]
    SourceNotRemoved { origin: PathBuf, destination: PathBuf, cause: String },
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct OpOutcome {
    pub path: PathBuf,
    pub error: Option<String>,
}

/// Acumulador de progreso. Existe para que copiar un árbol pueda reportar
/// bytes sin que cada nivel de recursión tenga que capturar closures anidadas.
pub struct Progress<'a> {
    pub done: u64,
    pub total: u64,
    pub sink: &'a mut dyn FnMut(u64, u64),
}

impl Progress<'_> {
    pub fn add(&mut self, bytes: u64) {
        self.set(self.done + bytes);
    }

    pub fn set(&mut self, done: u64) {
        self.done = done;
        let (d, t) = (self.done, self.total);
        (self.sink)(d, t);
    }
}

pub fn validate_name(name: &str) -> Result<(), OpError> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0') {
        return Err(OpError::InvalidName(name.to_string()));
    }
    Ok(())
}

/// ¿Hay una entrada con este nombre en el directorio? `Path::exists` sigue los
/// enlaces simbólicos, así que uno roto —que ocupa su nombre igual que
/// cualquier otra entrada, y que `fm` lista— le parecería inexistente.
fn entry_exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// ¿Las dos rutas nombran el mismo archivo del disco? En un volumen insensible
/// a mayúsculas «foo.txt» y «FOO.txt» son la misma entrada; en uno sensible
/// —APFS y HFS+ también se formatean así— son dos archivos distintos. El
/// dispositivo y el inodo contestan a eso sin tener que adivinar cómo se
/// comporta el sistema de archivos. Se miran los enlaces simbólicos sin
/// seguirlos: un enlace y aquello a lo que apunta son dos entradas distintas.
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(a)
        .ok()
        .zip(std::fs::symlink_metadata(b).ok())
        .is_some_and(|(x, y)| x.dev() == y.dev() && x.ino() == y.ino())
}

/// ¿Son estos dos nombres el mismo salvo por la capitalización? Se compara en
/// minúsculas y no con `eq_ignore_ascii_case` porque los nombres de archivo no
/// son ASCII: «RESUMÉ.txt» y «resumé.txt» también difieren solo en el caso.
fn differs_only_in_case(a: &str, b: &str) -> bool {
    a != b && a.to_lowercase() == b.to_lowercase()
}

/// Nombre libre para el paso intermedio del renombrado en dos pasos. No empieza
/// por punto a propósito: si el proceso muere entre los dos renames el archivo
/// se queda con este nombre, y uno oculto daría la impresión de haberse
/// perdido. Se busca uno que esté libre porque los PID se reutilizan y
/// renombrar sobre el temporal de una ejecución anterior lo destruiría.
fn free_temp_name(parent: &Path) -> Option<PathBuf> {
    let pid = std::process::id();
    (0..100).map(|n| parent.join(format!("fm-rename-{pid}-{n}"))).find(|c| !entry_exists(c))
}

pub fn rename(from: &Path, new_name: &str) -> Result<PathBuf, OpError> {
    validate_name(new_name)?;
    if !entry_exists(from) {
        return Err(OpError::NotFound(from.to_path_buf()));
    }
    let parent = from.parent().ok_or_else(|| OpError::NotFound(from.to_path_buf()))?;
    let to = parent.join(new_name);

    let old_name = from.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    if old_name == new_name {
        return Ok(to);
    }

    // La pregunta no es si los dos nombres solo se diferencian en la
    // capitalización, sino si el destino es este mismo archivo con otro
    // nombre. En un volumen insensible lo es, y ahí `entry_exists(&to)` daría
    // un falso positivo; en uno sensible «foo.txt» y «FOO.txt» son dos
    // archivos y la colisión es de verdad, así que saltarse la comprobación
    // borraría el segundo sin dejar rastro ni en la Papelera.
    let same = same_file(&to, from);
    if entry_exists(&to) && !same {
        return Err(OpError::AlreadyExists(to));
    }

    // Que el destino sea este mismo inodo tiene dos causas muy distintas. Si
    // los nombres solo se diferencian en la capitalización, es el volumen
    // insensible el que los confunde y el renombrado en dos pasos de abajo es
    // exactamente lo que hace falta. Si se diferencian en algo más, son dos
    // enlaces duros: ahí POSIX define `rename` como un no-op con éxito —el
    // segundo paso no haría nada y el temporal se quedaría en la carpeta con
    // un nombre que nadie pidió—, y además no hay ningún renombrado que
    // hacer, porque el archivo ya se llama así. `mv` contesta lo mismo.
    if same && !differs_only_in_case(&old_name, new_name) {
        return Err(OpError::SameFile { from: old_name, to: new_name.to_string() });
    }

    if same {
        // El sistema los considera el mismo archivo, así que el rename directo
        // sería un no-op silencioso: hay que pasar por un nombre temporal.
        let Some(tmp) = free_temp_name(parent) else {
            return Err(OpError::Io(std::io::Error::other(
                "no free temporary name left for renaming",
            )));
        };
        std::fs::rename(from, &tmp)?;
        if let Err(e) = std::fs::rename(&tmp, &to) {
            // El primer paso ya está hecho: o se deshace, o hay que decir
            // dónde ha quedado el archivo en lugar de darlo por perdido.
            if std::fs::rename(&tmp, from).is_ok() {
                return Err(e.into());
            }
            return Err(OpError::Io(std::io::Error::other(format!(
                "could not rename ({e}) and the file was left at \"{}\"",
                tmp.display()
            ))));
        }
    } else {
        std::fs::rename(from, &to)?;
    }
    Ok(to)
}

pub fn is_descendant(child: &Path, ancestor: &Path) -> bool {
    let c = child.canonicalize().unwrap_or_else(|_| child.to_path_buf());
    let a = ancestor.canonicalize().unwrap_or_else(|_| ancestor.to_path_buf());
    c.starts_with(&a)
}

fn tree_bytes(path: &Path) -> u64 {
    let Ok(md) = std::fs::symlink_metadata(path) else { return 0 };
    if md.file_type().is_symlink() {
        return 0;
    }
    if !md.is_dir() {
        return md.len();
    }
    let Ok(rd) = std::fs::read_dir(path) else { return 0 };
    rd.filter_map(|e| e.ok()).map(|e| tree_bytes(&e.path())).sum()
}

pub fn copy_tree(src: &Path, dst: &Path, p: &mut Progress) -> Result<(), OpError> {
    let md = std::fs::symlink_metadata(src)?;

    if md.file_type().is_symlink() {
        let target = std::fs::read_link(src)?;
        std::os::unix::fs::symlink(target, dst)?;
        return Ok(());
    }

    if md.is_dir() {
        std::fs::create_dir_all(dst)?;
        for e in std::fs::read_dir(src)? {
            let e = e?;
            copy_tree(&e.path(), &dst.join(e.file_name()), p)?;
        }
        // En exFAT esto puede no aplicar nada; no es un error.
        let _ = std::fs::set_permissions(dst, md.permissions());
        return Ok(());
    }

    let n = std::fs::copy(src, dst)?;
    p.add(n);
    Ok(())
}

/// Quita del destino lo que la copia dejó a medias y cuenta en el error qué ha
/// sido de ello. Un árbol incompleto que nadie menciona es peor que el fallo:
/// tiene el nombre y la pinta del bueno, hasta pesa lo que parece razonable, y
/// el usuario puede borrar el original creyendo que el movimiento salió bien.
/// Solo se llama sobre un destino que no existía antes de copiar, así que todo
/// lo que haya ahí lo ha escrito esta operación.
fn discard_partial_copy(dst: &Path, cause: OpError) -> OpError {
    let Ok(md) = std::fs::symlink_metadata(dst) else {
        // No llegó a escribirse nada: no hay nada que contar.
        return cause;
    };
    let removed = if md.is_dir() {
        std::fs::remove_dir_all(dst)
    } else {
        std::fs::remove_file(dst)
    };
    match removed {
        Ok(()) => OpError::PartialCopyRemoved {
            destination: dst.to_path_buf(),
            cause: cause.to_string(),
        },
        Err(e) => OpError::PartialCopyLeft {
            destination: dst.to_path_buf(),
            cause: cause.to_string(),
            cleanup: e.to_string(),
        },
    }
}

fn move_one(src: &Path, dest_dir: &Path, p: &mut Progress) -> Result<(), OpError> {
    let name = src.file_name().ok_or_else(|| OpError::NotFound(src.to_path_buf()))?;
    if !entry_exists(src) {
        return Err(OpError::NotFound(src.to_path_buf()));
    }
    if src.parent() == Some(dest_dir) {
        // La interfaz corta este caso antes de llegar aquí, pero esta capa no
        // puede dar por bueno un movimiento que no ha movido nada: el resumen
        // diría «3 moved» sin que se haya tocado ninguno.
        return Err(OpError::AlreadyInDestination(src.to_path_buf()));
    }
    if src.is_dir() && is_descendant(dest_dir, src) {
        return Err(OpError::IntoOwnDescendant);
    }
    let dst = dest_dir.join(name);
    if entry_exists(&dst) {
        return Err(OpError::AlreadyExists(dst));
    }

    match std::fs::rename(src, &dst) {
        Ok(()) => Ok(()),
        // T9 → disco interno cae aquí: rename no cruza sistemas de archivos.
        Err(e) if e.kind() == ErrorKind::CrossesDevices => {
            if let Err(cause) = copy_tree(src, &dst, p) {
                return Err(discard_partial_copy(&dst, cause));
            }
            // El origen solo se borra si la copia terminó entera.
            let borrado = if src.is_dir() {
                std::fs::remove_dir_all(src)
            } else {
                std::fs::remove_file(src)
            };
            if let Err(e) = borrado {
                // Aquí no se puede deshacer nada: borrar la copia buena del
                // destino para «dejarlo como estaba» sería tirar el único
                // trabajo que sí salió bien. Se cuenta lo que hay.
                return Err(OpError::SourceNotRemoved {
                    origin: src.to_path_buf(),
                    destination: dst,
                    cause: e.to_string(),
                });
            }
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

pub fn move_items(items: &[PathBuf], dest_dir: &Path, sink: &mut dyn FnMut(u64, u64)) -> Vec<OpOutcome> {
    let sizes: Vec<u64> = items.iter().map(|p| tree_bytes(p)).collect();
    let total: u64 = sizes.iter().sum();
    let mut p = Progress { done: 0, total, sink };
    let mut out = Vec::with_capacity(items.len());

    for (item, size) in items.iter().zip(&sizes) {
        let base = p.done;
        let res = move_one(item, dest_dir, &mut p);
        // Un rename instantáneo no reporta bytes: normalizamos el acumulado.
        p.set(base + size);
        out.push(OpOutcome {
            path: item.clone(),
            error: res.err().map(|e| e.to_string()),
        });
    }
    out
}

pub fn trash(items: &[PathBuf]) -> Vec<OpOutcome> {
    items
        .iter()
        .map(|p| OpOutcome {
            path: p.clone(),
            error: trash::delete(p).err().map(|e| e.to_string()),
        })
        .collect()
}

pub fn delete_permanent(items: &[PathBuf]) -> Vec<OpOutcome> {
    items
        .iter()
        .map(|p| {
            let res = if p.is_dir() && !p.is_symlink() {
                std::fs::remove_dir_all(p)
            } else {
                std::fs::remove_file(p)
            };
            OpOutcome {
                path: p.clone(),
                error: res.err().map(|e| e.to_string()),
            }
        })
        .collect()
}

#[cfg(test)]
// clippy::cloned_ref_to_slice_refs preferiría `std::slice::from_ref(&x)` en
// lugar de `&[x.clone()]`; los tests se dejan tal como los da el brief.
#[allow(clippy::cloned_ref_to_slice_refs)]
mod tests {
    use std::fs;
    use tempfile::TempDir;
    use super::*;

    #[test]
    fn rechaza_nombres_invalidos() {
        assert!(validate_name("").is_err());
        assert!(validate_name(".").is_err());
        assert!(validate_name("..").is_err());
        assert!(validate_name("a/b").is_err());
        assert!(validate_name("normal.txt").is_ok());
    }

    #[test]
    fn renombrar_rechaza_si_el_destino_ya_existe() {
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("a.txt"), b"a").unwrap();
        fs::write(d.path().join("b.txt"), b"b").unwrap();
        let err = rename(&d.path().join("a.txt"), "b.txt").unwrap_err();
        assert!(matches!(err, OpError::AlreadyExists(_)));
    }

    #[test]
    fn renombrar_solo_la_capitalizacion_funciona_en_sistemas_insensibles() {
        // APFS y exFAT son insensibles a mayúsculas: sin el paso por un
        // temporal, este rename sería un no-op silencioso.
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("foo.txt"), b"x").unwrap();
        let nuevo = rename(&d.path().join("foo.txt"), "FOO.txt").unwrap();
        let leidos: Vec<String> = fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(leidos, vec!["FOO.txt"]);
        assert!(nuevo.ends_with("FOO.txt"));
    }

    /// ¿Distingue este volumen «foo» de «FOO»? APFS y HFS+ se pueden formatear
    /// en las dos variantes, y la colisión peligrosa del renombrado solo puede
    /// construirse en la sensible, donde los dos archivos coexisten. Se sondea
    /// con dos nombres desechables dentro del propio directorio del test; si
    /// resulta insensible, quien llama debe saltarse el test en vez de
    /// fallarlo, para que siga siendo portable.
    fn volumen_sensible_a_mayusculas(dir: &Path) -> bool {
        let minusculas = dir.join(".fm-sonda-caso");
        let mayusculas = dir.join(".FM-SONDA-CASO");
        fs::write(&minusculas, b"sonda").unwrap();
        let sensible = fs::symlink_metadata(&mayusculas).is_err();
        let _ = fs::remove_file(&minusculas);
        let _ = fs::remove_file(&mayusculas);
        sensible
    }

    /// El caso que destruye datos: en un volumen sensible «foo.txt» y
    /// «FOO.txt» son dos archivos, y renombrar el primero sobre el segundo
    /// tiene que ser una colisión, no un paso por un temporal que borra el
    /// segundo sin dejar rastro ni en la Papelera.
    ///
    /// Va marcado `#[ignore]` porque solo puede montarse en un volumen
    /// sensible a mayúsculas, y la instalación por defecto de macOS —de donde
    /// sale `TMPDIR`— no lo es. Antes se saltaba solo, en silencio: `cargo
    /// test` decía `ok` y el motivo únicamente aparecía con `--nocapture`, así
    /// que el test de la peor regresión del proyecto no se ejecutaba y nada lo
    /// avisaba. Ignorado sale en el resumen, y quien lo pide explícitamente en
    /// una máquina que no puede correrlo se lleva un fallo ruidoso en vez de
    /// un `ok` vacío. La rama del «mismo archivo» sí se cubre en cualquier
    /// máquina con enlaces duros: ver
    /// `renombrar_un_archivo_sobre_su_enlace_duro_se_rechaza_sin_dejar_temporales`.
    #[test]
    #[ignore = "necesita un volumen sensible a mayúsculas: formatea uno (APFS \
                Case-sensitive), apunta ahí TMPDIR y lanza `cargo test -- --ignored`"]
    fn renombrar_no_pisa_otro_archivo_que_solo_difiere_en_mayusculas() {
        let d = TempDir::new().unwrap();
        assert!(
            volumen_sensible_a_mayusculas(d.path()),
            "este test se ha pedido a propósito, pero {:?} está en un volumen \
             insensible a mayúsculas, donde «foo.txt» y «FOO.txt» no pueden \
             coexistir y no hay colisión que provocar: apunta TMPDIR a un \
             volumen sensible a mayúsculas y vuelve a lanzarlo",
            d.path()
        );

        let minusculas = d.path().join("foo.txt");
        let mayusculas = d.path().join("FOO.txt");
        fs::write(&minusculas, b"contenido de minusculas").unwrap();
        fs::write(&mayusculas, b"CONTENIDO DE MAYUSCULAS - NO DEBE PERDERSE").unwrap();

        let err = rename(&minusculas, "FOO.txt").unwrap_err();

        assert!(matches!(err, OpError::AlreadyExists(_)), "se esperaba colisión, no {err:?}");
        assert_eq!(
            fs::read(&mayusculas).unwrap(),
            b"CONTENIDO DE MAYUSCULAS - NO DEBE PERDERSE",
            "el archivo del destino se ha perdido"
        );
        assert_eq!(fs::read(&minusculas).unwrap(), b"contenido de minusculas");
    }

    #[test]
    fn renombrar_un_archivo_sobre_su_enlace_duro_se_rechaza_sin_dejar_temporales() {
        // Dos enlaces duros son un inodo con dos nombres, y es la única forma
        // portable de ejercitar la rama del «mismo archivo». Aquí el
        // renombrado en dos pasos no sirve: POSIX define `rename` como un
        // no-op con éxito entre dos nombres del mismo inodo, así que el
        // segundo paso decía que sí sin mover nada y el temporal se quedaba
        // en la carpeta. Como además no hay nada que renombrar —el archivo ya
        // se llama «b.txt»—, la respuesta correcta es rechazarlo, que es lo
        // que contesta `mv`.
        let d = TempDir::new().unwrap();
        let uno = d.path().join("a.txt");
        let otro = d.path().join("b.txt");
        fs::write(&uno, b"un unico inodo").unwrap();
        if fs::hard_link(&uno, &otro).is_err() {
            eprintln!(
                "saltando renombrar_un_archivo_sobre_su_enlace_duro_se_rechaza_sin_dejar_temporales: \
                 el volumen de {:?} no admite enlaces duros",
                d.path()
            );
            return;
        }

        let err = rename(&uno, "b.txt").unwrap_err();

        assert!(matches!(err, OpError::SameFile { .. }), "se esperaba «el mismo archivo», no {err:?}");
        let mut leidos: Vec<String> = fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        leidos.sort();
        assert_eq!(leidos, vec!["a.txt", "b.txt"], "ni se ha tocado nada ni ha quedado un temporal");
        assert_eq!(fs::read(&otro).unwrap(), b"un unico inodo");
    }

    #[test]
    fn renombrar_un_enlace_simbolico_roto_funciona() {
        // Un enlace roto ocupa un nombre en el directorio y `fm` lo lista,
        // así que tiene que poder renombrarse aunque su destino no exista.
        let d = TempDir::new().unwrap();
        let enlace = d.path().join("roto");
        std::os::unix::fs::symlink(d.path().join("no-existe"), &enlace).unwrap();

        let nuevo = rename(&enlace, "renombrado").unwrap();

        assert_eq!(nuevo, d.path().join("renombrado"));
        assert!(fs::symlink_metadata(&nuevo).unwrap().file_type().is_symlink());
        assert!(fs::symlink_metadata(&enlace).is_err());
    }

    #[test]
    fn mover_un_enlace_simbolico_roto_funciona() {
        let d = TempDir::new().unwrap();
        let destino = d.path().join("destino");
        fs::create_dir(&destino).unwrap();
        let enlace = d.path().join("roto");
        std::os::unix::fs::symlink(d.path().join("no-existe"), &enlace).unwrap();

        let out = move_items(std::slice::from_ref(&enlace), &destino, &mut |_, _| {});

        assert!(out[0].error.is_none(), "{:?}", out[0].error);
        assert!(
            fs::symlink_metadata(destino.join("roto")).unwrap().file_type().is_symlink(),
            "el enlace debería estar ya en el destino"
        );
        assert!(fs::symlink_metadata(&enlace).is_err());
    }

    #[test]
    fn mover_no_pisa_un_enlace_simbolico_roto_del_destino() {
        // Un enlace roto en el destino ocupa el nombre igual que cualquier
        // otra entrada: es una colisión, no un hueco libre.
        let d = TempDir::new().unwrap();
        let destino = d.path().join("destino");
        fs::create_dir(&destino).unwrap();
        let origen = d.path().join("a.txt");
        fs::write(&origen, b"contenido").unwrap();
        std::os::unix::fs::symlink(destino.join("no-existe"), destino.join("a.txt")).unwrap();

        let out = move_items(std::slice::from_ref(&origen), &destino, &mut |_, _| {});

        assert!(out[0].error.is_some(), "el enlace roto del destino es una colisión");
        assert!(origen.exists(), "el origen no se ha tocado");
        assert!(
            fs::symlink_metadata(destino.join("a.txt")).unwrap().file_type().is_symlink(),
            "el enlace del destino sigue en su sitio"
        );
    }

    #[test]
    fn mover_al_directorio_en_el_que_ya_esta_es_un_error() {
        let d = TempDir::new().unwrap();
        let a = d.path().join("a.txt");
        fs::write(&a, b"hola").unwrap();

        let out = move_items(std::slice::from_ref(&a), d.path(), &mut |_, _| {});

        assert!(out[0].error.is_some(), "un movimiento que no mueve nada no es un éxito");
        assert!(a.exists());
    }

    #[test]
    fn no_deja_mover_una_carpeta_dentro_de_si_misma() {
        let d = TempDir::new().unwrap();
        let padre = d.path().join("padre");
        let hijo = padre.join("hijo");
        fs::create_dir_all(&hijo).unwrap();
        let out = move_items(&[padre.clone()], &hijo, &mut |_, _| {});
        assert!(out[0].error.is_some());
        assert!(padre.exists(), "el origen no se ha tocado");
    }

    #[test]
    fn copy_tree_replica_el_arbol_entero_y_reporta_bytes() {
        let d = TempDir::new().unwrap();
        let src = d.path().join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), vec![b'x'; 100]).unwrap();
        fs::write(src.join("sub/b.txt"), vec![b'y'; 200]).unwrap();

        let mut visto = 0u64;
        let mut sink = |done: u64, _total: u64| visto = done;
        let mut p = Progress { done: 0, total: 300, sink: &mut sink };
        copy_tree(&src, &d.path().join("dst"), &mut p).unwrap();

        assert_eq!(fs::read(d.path().join("dst/a.txt")).unwrap().len(), 100);
        assert_eq!(fs::read(d.path().join("dst/sub/b.txt")).unwrap().len(), 200);
        assert_eq!(visto, 300);
    }

    #[test]
    fn mover_dentro_del_mismo_volumen_conserva_el_contenido() {
        let d = TempDir::new().unwrap();
        let destino = d.path().join("destino");
        fs::create_dir(&destino).unwrap();
        fs::write(d.path().join("a.txt"), b"hola").unwrap();

        let out = move_items(&[d.path().join("a.txt")], &destino, &mut |_, _| {});
        assert!(out[0].error.is_none(), "{:?}", out[0].error);
        assert!(!d.path().join("a.txt").exists());
        assert_eq!(fs::read(destino.join("a.txt")).unwrap(), b"hola");
    }

    #[test]
    fn detecta_descendencia() {
        let d = TempDir::new().unwrap();
        let hijo = d.path().join("a/b");
        fs::create_dir_all(&hijo).unwrap();
        assert!(is_descendant(&hijo, d.path()));
        assert!(is_descendant(d.path(), d.path()));
        assert!(!is_descendant(d.path(), &hijo));
    }

    #[test]
    fn borrado_permanente_elimina_de_verdad() {
        let d = TempDir::new().unwrap();
        let f = d.path().join("a.txt");
        fs::write(&f, b"x").unwrap();
        let out = delete_permanent(&[f.clone()]);
        assert!(out[0].error.is_none());
        assert!(!f.exists());
    }

    /// Sondea si `a` y `b` viven en volúmenes distintos, con un archivo
    /// desechable —nunca el árbol que el test va a mover— y observando si
    /// intentar moverlo de uno a otro devuelve `ErrorKind::CrossesDevices`.
    /// Si en esta máquina resultan ser el mismo volumen, quien llama debe
    /// saltarse el test en vez de fallarlo, para que siga siendo portable.
    fn en_volumenes_distintos(a: &Path, b: &Path) -> bool {
        let origen = a.join(".fm-sonda");
        let destino = b.join(".fm-sonda");
        fs::write(&origen, b"sonda").unwrap();
        match std::fs::rename(&origen, &destino) {
            Ok(()) => {
                let _ = fs::remove_file(&destino);
                false
            }
            Err(e) if e.kind() == ErrorKind::CrossesDevices => {
                let _ = fs::remove_file(&origen);
                true
            }
            Err(e) => panic!("fallo inesperado al sondear volúmenes: {e}"),
        }
    }

    #[test]
    fn mover_entre_volumenes_distintos_copia_el_arbol_y_borra_el_origen() {
        // Origen en el volumen del repositorio (T9, exFAT); destino en
        // TMPDIR (disco interno, APFS). Si en esta máquina no resultan ser
        // volúmenes distintos, el test se salta en vez de fallar.
        let d1 = tempfile::Builder::new()
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .unwrap();
        let d2 = TempDir::new().unwrap();

        if !en_volumenes_distintos(d1.path(), d2.path()) {
            eprintln!(
                "saltando mover_entre_volumenes_distintos_copia_el_arbol_y_borra_el_origen: \
                 {:?} y {:?} están en el mismo volumen en esta máquina",
                d1.path(),
                d2.path()
            );
            return;
        }

        let src = d1.path().join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), vec![b'x'; 100]).unwrap();
        fs::write(src.join("sub/b.txt"), vec![b'y'; 200]).unwrap();

        let dest_dir = d2.path().join("destino");
        fs::create_dir(&dest_dir).unwrap();

        let out = move_items(std::slice::from_ref(&src), &dest_dir, &mut |_, _| {});

        assert!(out[0].error.is_none(), "{:?}", out[0].error);
        assert!(!src.exists(), "el origen debería haberse borrado tras la copia");
        assert_eq!(fs::read(dest_dir.join("src/a.txt")).unwrap().len(), 100);
        assert_eq!(fs::read(dest_dir.join("src/sub/b.txt")).unwrap().len(), 200);
    }

    #[test]
    fn si_la_copia_entre_volumenes_falla_el_origen_sobrevive() {
        use std::os::unix::fs::PermissionsExt;

        // Dirección deliberada, no invertir: exFAT (T9) ignora chmod en
        // silencio, así que el volumen que hay que poder bloquear con
        // permisos —el destino— tiene que ser el disco interno (APFS).
        let d1 = tempfile::Builder::new()
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .unwrap();
        let d2 = TempDir::new().unwrap();

        if !en_volumenes_distintos(d1.path(), d2.path()) {
            eprintln!(
                "saltando si_la_copia_entre_volumenes_falla_el_origen_sobrevive: \
                 {:?} y {:?} están en el mismo volumen en esta máquina",
                d1.path(),
                d2.path()
            );
            return;
        }

        let src = d1.path().join("origen.txt");
        fs::write(&src, b"contenido intacto").unwrap();

        let dest_dir = d2.path().join("destino");
        fs::create_dir(&dest_dir).unwrap();
        let permisos_originales = fs::metadata(&dest_dir).unwrap().permissions();
        let mut solo_lectura = permisos_originales.clone();
        solo_lectura.set_mode(0o555);
        fs::set_permissions(&dest_dir, solo_lectura).unwrap();

        let out = move_items(std::slice::from_ref(&src), &dest_dir, &mut |_, _| {});

        // Restaurar antes de las aserciones: si algo de abajo hace fallar el
        // test, el TempDir todavía tiene que poder limpiarse.
        fs::set_permissions(&dest_dir, permisos_originales).unwrap();

        assert!(out[0].error.is_some(), "se esperaba que la copia fallase");
        assert!(src.exists(), "el origen no debería borrarse si la copia falló");
        assert_eq!(fs::read(&src).unwrap(), b"contenido intacto");
    }

    #[test]
    fn si_el_original_no_se_puede_borrar_tras_copiarlo_el_error_dice_que_hay_dos_copias() {
        use std::os::unix::fs::PermissionsExt;

        // El desenlace más confuso de un movimiento entre volúmenes: la copia
        // termina entera y es el borrado del original el que falla. Lo que
        // queda no es ni un movimiento ni un fallo, es una copia, y el usuario
        // no puede adivinar de un error de `unlink` si su archivo se movió, se
        // copió o se perdió.
        //
        // Dirección deliberada: lo que hay que poder bloquear con permisos es
        // la carpeta del ORIGEN —sin permiso de escritura no se puede
        // desenlazar lo que hay dentro, pero sí leerlo, así que la copia
        // termina y el borrado no—, y exFAT (T9) ignora chmod en silencio; el
        // origen va entonces en el disco interno (APFS) y el destino en T9.
        let d1 = TempDir::new().unwrap();
        let d2 = tempfile::Builder::new()
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .unwrap();

        if !en_volumenes_distintos(d1.path(), d2.path()) {
            eprintln!(
                "saltando si_el_original_no_se_puede_borrar_tras_copiarlo_el_error_dice_que_hay_dos_copias: \
                 {:?} y {:?} están en el mismo volumen en esta máquina",
                d1.path(),
                d2.path()
            );
            return;
        }

        let bloqueada = d1.path().join("bloqueada");
        fs::create_dir(&bloqueada).unwrap();
        let src = bloqueada.join("origen.txt");
        fs::write(&src, b"contenido completo").unwrap();

        let dest_dir = d2.path().join("destino");
        fs::create_dir(&dest_dir).unwrap();

        let permisos_originales = fs::metadata(&bloqueada).unwrap().permissions();
        fs::set_permissions(&bloqueada, fs::Permissions::from_mode(0o555)).unwrap();

        let out = move_items(std::slice::from_ref(&src), &dest_dir, &mut |_, _| {});

        // Restaurar antes de las aserciones: si algo de abajo hace fallar el
        // test, el TempDir todavía tiene que poder limpiarse.
        fs::set_permissions(&bloqueada, permisos_originales).unwrap();

        let err = out[0].error.clone().expect("se esperaba que el borrado del original fallase");
        assert_eq!(
            fs::read(dest_dir.join("origen.txt")).unwrap(),
            b"contenido completo",
            "la copia del destino sí terminó entera"
        );
        assert_eq!(fs::read(&src).unwrap(), b"contenido completo", "y el original sigue donde estaba");
        assert!(
            err.contains("was copied") && err.contains("in full"),
            "el error tiene que decir que la copia se completó entera: {err}"
        );
        assert!(
            err.contains("the original could not be removed"),
            "y que lo que falló fue borrar el original: {err}"
        );
        assert!(
            err.contains("in each place"),
            "y que ahora hay una copia completa en los dos sitios: {err}"
        );
    }

    #[test]
    fn si_la_copia_entre_volumenes_falla_a_medias_no_queda_nada_en_el_destino() {
        use std::os::unix::fs::PermissionsExt;

        // Dirección deliberada, inversa a la del test de arriba: aquí lo que
        // hay que poder bloquear con permisos es un archivo del ORIGEN, para
        // que la copia reviente con parte del árbol ya escrita, y exFAT (T9)
        // ignora chmod en silencio; así que el origen va en el disco interno
        // (APFS) y el destino en T9.
        let d1 = TempDir::new().unwrap();
        let d2 = tempfile::Builder::new()
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .unwrap();

        if !en_volumenes_distintos(d1.path(), d2.path()) {
            eprintln!(
                "saltando si_la_copia_entre_volumenes_falla_a_medias_no_queda_nada_en_el_destino: \
                 {:?} y {:?} están en el mismo volumen en esta máquina",
                d1.path(),
                d2.path()
            );
            return;
        }

        let arbol = d1.path().join("arbol");
        fs::create_dir_all(arbol.join("sub")).unwrap();
        fs::write(arbol.join("a.txt"), vec![b'x'; 50]).unwrap();
        fs::write(arbol.join("sub/b.txt"), vec![b'y'; 50]).unwrap();
        let ilegible = arbol.join("sub/ilegible.txt");
        fs::write(&ilegible, vec![b'z'; 50]).unwrap();
        fs::set_permissions(&ilegible, fs::Permissions::from_mode(0o000)).unwrap();

        let dest_dir = d2.path().join("destino");
        fs::create_dir(&dest_dir).unwrap();

        let out = move_items(std::slice::from_ref(&arbol), &dest_dir, &mut |_, _| {});

        // Restaurar antes de las aserciones: si algo de abajo hace fallar el
        // test, el TempDir todavía tiene que poder limpiarse.
        let _ = fs::set_permissions(&ilegible, fs::Permissions::from_mode(0o644));

        let err = out[0].error.clone().expect("se esperaba que la copia fallase");
        assert!(arbol.exists(), "el origen no debería borrarse si la copia falló");
        assert!(
            fs::symlink_metadata(dest_dir.join("arbol")).is_err(),
            "el destino se ha quedado con una copia a medias que parece buena: {:?}",
            fs::read_dir(dest_dir.join("arbol"))
                .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name()).collect::<Vec<_>>())
        );
        assert!(
            err.contains("destination"),
            "el error tiene que decir qué ha pasado con el destino: {err}"
        );
    }
}
