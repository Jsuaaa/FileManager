//! Operaciones sobre archivos: renombrar, mover, papelera y borrado.
#![allow(dead_code, unused_variables)]

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum OpError {
    #[error("«{0}» ya existe")]
    AlreadyExists(PathBuf),
    #[error("no se puede mover una carpeta dentro de sí misma")]
    IntoOwnDescendant,
    #[error("no existe: {0}")]
    NotFound(PathBuf),
    #[error("nombre inválido: «{0}»")]
    InvalidName(String),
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

pub fn rename(from: &Path, new_name: &str) -> Result<PathBuf, OpError> {
    validate_name(new_name)?;
    if !from.exists() {
        return Err(OpError::NotFound(from.to_path_buf()));
    }
    let parent = from.parent().ok_or_else(|| OpError::NotFound(from.to_path_buf()))?;
    let to = parent.join(new_name);

    let old_name = from.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    if old_name == new_name {
        return Ok(to);
    }

    // En APFS y exFAT «Foo» y «foo» son el mismo archivo, así que `to.exists()`
    // daría un falso positivo y el rename directo sería un no-op.
    let solo_capitalizacion = old_name.to_lowercase() == new_name.to_lowercase();

    if solo_capitalizacion {
        let tmp = parent.join(format!(".fm-rename-{}", std::process::id()));
        std::fs::rename(from, &tmp)?;
        std::fs::rename(&tmp, &to)?;
    } else {
        if to.exists() {
            return Err(OpError::AlreadyExists(to));
        }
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

fn move_one(src: &Path, dest_dir: &Path, p: &mut Progress) -> Result<(), OpError> {
    let name = src.file_name().ok_or_else(|| OpError::NotFound(src.to_path_buf()))?;
    if !src.exists() {
        return Err(OpError::NotFound(src.to_path_buf()));
    }
    if src.parent() == Some(dest_dir) {
        return Ok(());
    }
    if src.is_dir() && is_descendant(dest_dir, src) {
        return Err(OpError::IntoOwnDescendant);
    }
    let dst = dest_dir.join(name);
    if dst.exists() {
        return Err(OpError::AlreadyExists(dst));
    }

    match std::fs::rename(src, &dst) {
        Ok(()) => Ok(()),
        // T9 → disco interno cae aquí: rename no cruza sistemas de archivos.
        Err(e) if e.kind() == ErrorKind::CrossesDevices => {
            copy_tree(src, &dst, p)?;
            // El origen solo se borra si la copia terminó entera.
            if src.is_dir() {
                std::fs::remove_dir_all(src)?;
            } else {
                std::fs::remove_file(src)?;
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
}
