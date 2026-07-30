//! Lectura y ordenación del contenido de un directorio.
//!
//! TAREA 3: aquí solo están los tipos y las firmas.
#![allow(dead_code, unused_variables)]

use std::cmp::Ordering;
use std::path::Path;

use crate::fs::entry::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Modified,
    Kind,
}

impl SortKey {
    /// Name → Size → Modified → Kind → Name.
    pub fn next(self) -> SortKey {
        match self {
            SortKey::Name => SortKey::Size,
            SortKey::Size => SortKey::Modified,
            SortKey::Modified => SortKey::Kind,
            SortKey::Kind => SortKey::Name,
        }
    }

    /// "nombre" | "peso" | "fecha" | "tipo".
    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => "nombre",
            SortKey::Size => "peso",
            SortKey::Modified => "fecha",
            SortKey::Kind => "tipo",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ListOptions {
    pub show_hidden: bool,
    pub sort: SortKey,
    pub reverse: bool,
}

pub fn read_dir(path: &Path, opts: &ListOptions) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for dirent in std::fs::read_dir(path)? {
        // Una entrada ilegible se salta: es un caso normal, no un fallo.
        let Ok(dirent) = dirent else { continue };
        let Ok(entry) = Entry::from_dir_entry(&dirent) else { continue };
        if entry.hidden && !opts.show_hidden {
            continue;
        }
        out.push(entry);
    }
    sort_entries(&mut out, opts, |_| None);
    Ok(out)
}

fn name_cmp(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b))
}

pub fn sort_entries(
    entries: &mut [Entry],
    opts: &ListOptions,
    size_of: impl Fn(&Path) -> Option<u64>,
) {
    entries.sort_by(|a, b| {
        // Las carpetas van siempre primero, y esto NO se invierte con `reverse`.
        let by_kind = b.is_dir().cmp(&a.is_dir());
        if by_kind != Ordering::Equal {
            return by_kind;
        }

        // La partición conocido/desconocido también queda exenta de `reverse`:
        // lo que aún se está calculando se queda al final pase lo que pase,
        // para que no salte bajo el cursor del usuario según van llegando los
        // tamaños. `reverse` solo invierte el orden dentro de lo ya conocido;
        // la cola de desconocidos se ordena por nombre y tampoco se invierte.
        if opts.sort == SortKey::Size {
            let sa = if a.is_dir() { size_of(&a.path) } else { Some(a.len) };
            let sb = if b.is_dir() { size_of(&b.path) } else { Some(b.len) };
            return match (sa, sb) {
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => name_cmp(&a.name, &b.name),
                (Some(x), Some(y)) => {
                    let ord = y.cmp(&x);
                    if opts.reverse { ord.reverse() } else { ord }
                }
            };
        }

        let ord = match opts.sort {
            SortKey::Name => name_cmp(&a.name, &b.name),
            SortKey::Modified => b.modified.cmp(&a.modified),
            SortKey::Kind => a.extension().cmp(&b.extension()).then_with(|| name_cmp(&a.name, &b.name)),
            SortKey::Size => unreachable!("gestionado arriba, exento de reverse"),
        };

        if opts.reverse { ord.reverse() } else { ord }
    });
}

#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::TempDir;
    use super::*;
    use crate::fs::entry::EntryKind;

    fn arbol() -> TempDir {
        let d = TempDir::new().unwrap();
        fs::create_dir(d.path().join("zeta")).unwrap();
        fs::create_dir(d.path().join("alfa")).unwrap();
        fs::write(d.path().join("medio.txt"), vec![b'x'; 500]).unwrap();
        fs::write(d.path().join("grande.bin"), vec![b'x'; 5000]).unwrap();
        fs::write(d.path().join(".oculto"), b"x").unwrap();
        fs::write(d.path().join("._sidecar"), b"x").unwrap();
        fs::write(d.path().join(".DS_Store"), b"x").unwrap();
        d
    }

    fn nombres(v: &[Entry]) -> Vec<&str> {
        v.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn oculta_los_puntos_y_el_ruido_de_macos_por_defecto() {
        let d = arbol();
        let opts = ListOptions::default();
        let v = read_dir(d.path(), &opts).unwrap();
        assert_eq!(nombres(&v), vec!["alfa", "zeta", "grande.bin", "medio.txt"]);
    }

    #[test]
    fn muestra_los_ocultos_cuando_se_pide() {
        let d = arbol();
        let opts = ListOptions { show_hidden: true, ..Default::default() };
        let v = read_dir(d.path(), &opts).unwrap();
        assert!(v.iter().any(|e| e.name == ".DS_Store"));
        assert!(v.iter().any(|e| e.name == "._sidecar"));
        assert_eq!(v.len(), 7);
    }

    #[test]
    fn las_carpetas_van_primero_incluso_al_invertir() {
        let d = arbol();
        let opts = ListOptions { reverse: true, ..Default::default() };
        let v = read_dir(d.path(), &opts).unwrap();
        assert!(v[0].is_dir() && v[1].is_dir());
        assert_eq!(nombres(&v), vec!["zeta", "alfa", "medio.txt", "grande.bin"]);
    }

    #[test]
    fn ordena_por_peso_dejando_al_final_lo_que_aun_no_se_ha_calculado() {
        let d = arbol();
        let opts = ListOptions { sort: SortKey::Size, ..Default::default() };
        let mut v = read_dir(d.path(), &opts).unwrap();
        // "alfa" tiene peso conocido, "zeta" todavía no: alfa debe ir antes.
        let alfa = d.path().join("alfa");
        sort_entries(&mut v, &opts, |p| if p == alfa { Some(9_000) } else { None });
        assert_eq!(nombres(&v), vec!["alfa", "zeta", "grande.bin", "medio.txt"]);
    }

    #[test]
    fn lo_desconocido_va_al_final_tambien_al_invertir_el_orden_por_peso() {
        let d = arbol();
        let opts = ListOptions { sort: SortKey::Size, reverse: true, ..Default::default() };
        let mut v = read_dir(d.path(), &opts).unwrap();
        let alfa = d.path().join("alfa");
        sort_entries(&mut v, &opts, |p| if p == alfa { Some(9_000) } else { None });
        // alfa tiene peso conocido y zeta no: alfa va antes aunque el orden esté invertido.
        // Entre los archivos sí se aplica: medio.txt (500) antes que grande.bin (5000).
        assert_eq!(nombres(&v), vec!["alfa", "zeta", "medio.txt", "grande.bin"]);
    }

    #[test]
    fn no_sigue_los_enlaces_simbolicos_al_clasificar() {
        let d = TempDir::new().unwrap();
        fs::create_dir(d.path().join("destino")).unwrap();
        std::os::unix::fs::symlink(d.path().join("destino"), d.path().join("enlace")).unwrap();
        let v = read_dir(d.path(), &ListOptions::default()).unwrap();
        let enlace = v.iter().find(|e| e.name == "enlace").unwrap();
        assert!(matches!(enlace.kind, EntryKind::Symlink { to_dir: true, broken: false }));
    }
}
