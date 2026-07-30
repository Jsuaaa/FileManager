//! `fm`, gestor de archivos para terminal.
//!
//! El binario vive en `src/main.rs` y no es más que el arranque de la
//! terminal y el bucle de eventos; toda la lógica está aquí para que los
//! tests de integración de `tests/` puedan construir un `App` de verdad,
//! cosa que un crate solo-binario no permite.
pub mod app;
pub mod config;
pub mod event;
pub mod fs;
pub mod ui;
