//! Los números que ajustan el comportamiento de la aplicación: tiempos,
//! topes, márgenes y proporciones de la interfaz.
//!
//! Están todos aquí y no repartidos por el código porque cada uno es una
//! decisión, no un detalle de implementación: quien quiera cambiar cuánto
//! dura un toast, cuántas rutas se puntúan o cómo se reparte el ancho de las
//! tres columnas tiene un solo sitio donde mirar. El porqué de cada valor
//! viaja con él, en su comentario.
//!
//! Lo que NO vive aquí: la paleta (colores, iconos y los umbrales de peso que
//! deciden de qué color se pinta cada tamaño), que es cosa de `ui::theme`.

use std::time::Duration;

// --- Bucle de eventos -------------------------------------------------------

/// Cada cuánto late el reloj de la aplicación. Es el ritmo de todo lo que se
/// resuelve por tiempo y no por tecla: la animación del spinner, la caducidad
/// de los toasts, el debounce de la vista previa y el freno de la
/// re-puntuación de la búsqueda.
pub const TICK: Duration = Duration::from_millis(120);

// --- Interfaz ---------------------------------------------------------------

/// Un toast dura unos cuatro segundos, y el tick va a 120 ms.
pub const TOAST_FRAMES: u16 = 33;

/// Reparto horizontal de las tres columnas, en porcentaje del ancho total. La
/// del padre es solo un recordatorio de dónde se está y se lleva lo mínimo; la
/// central es la que se usa y manda; la vista previa se queda con el resto,
/// que es lo que hace falta para leer un texto sin envolver cada línea.
pub const PANE_PARENT_PCT: u16 = 20;
pub const PANE_CURRENT_PCT: u16 = 45;
pub const PANE_PREVIEW_PCT: u16 = 35;

/// Ancho de los diálogos que piden una decisión —confirmación, entrada de
/// texto y borrado permanente—. Los tres comparten ancho a propósito: se
/// encadenan unos con otros y el cuadro no debe cambiar de tamaño bajo los
/// ojos del usuario mientras decide.
pub const MODAL_WIDTH_CONFIRM: u16 = 60;

/// El de progreso es más estrecho: solo lleva la etiqueta del trabajo y la
/// barra, y no hay nada largo que envolver.
pub const MODAL_WIDTH_PROGRESS: u16 = 50;

/// El informe de fallos es el más ancho de todos: cada línea es una ruta
/// seguida del error del sistema, y envolverlas las vuelve ilegibles.
pub const MODAL_WIDTH_REPORT: u16 = 70;

/// La tabla de atajos lleva las columnas alineadas a mano, así que el ancho
/// del cuadro tiene que dar de sí para la fila más larga: si no, el borde la
/// parte y la alineación deja de significar nada.
pub const MODAL_WIDTH_HELP: u16 = 66;

/// Celdas de la barra de progreso. El porcentaje se reparte sobre ellas, de
/// modo que cada celda vale un 2,5 %.
pub const PROGRESS_BAR_CELLS: usize = 40;

/// Cuántos nombres se enumeran en el cuerpo de un diálogo de confirmación.
/// Más allá de esto el diálogo no cabría en la pantalla y el usuario acabaría
/// confirmando algo cuyo final no puede leer; el resto se resume en una línea.
pub const DIALOG_LIST_MAX: usize = 12;

// --- Vista previa -----------------------------------------------------------

/// Tiempo sin que se pida una nueva vista previa antes de calcularla de
/// verdad. Mantener pulsada `j` genera un evento de tecla por cada fila que
/// cruza el cursor; sin este margen, cada una leería un archivo del disco
/// para mostrar un fotograma que nadie llega a ver.
pub const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(80);

/// Cuántos bytes se leen para decidir si un archivo es texto o binario. No
/// hace falta leer más: si el arranque no es texto válido, el resto tampoco
/// se va a mostrar.
pub const PREVIEW_SNIFF: usize = 8 * 1024;

// --- Búsqueda ---------------------------------------------------------------

/// Cuántas rutas como mucho recoge un recorrido recursivo antes de pararse.
pub const SEARCH_PATH_LIMIT: usize = 200_000;

/// Cuántas rutas de una búsqueda recursiva se puntúan y se muestran. Ordenar
/// doscientas mil en cada pulsación sería trabajo tirado: nadie mira más allá
/// de las primeras.
pub const SEARCH_RANK_LIMIT: usize = 500;

/// Freno mínimo entre dos re-puntuaciones de lo que va recogiendo una
/// búsqueda recursiva. Un recorrido de 200 000 rutas entrega unos 98 lotes, y
/// puntuar de nuevo lo acumulado tras cada uno —una `String` y una puntuación
/// difusa por ruta, sobre un vector que no para de crecer— son millones de
/// puntuaciones en el hilo del bucle: se gastaba en el ranker justo la
/// fluidez que el recorrido en segundo plano compra.
pub const RANK_THROTTLE: Duration = Duration::from_millis(120);

/// …y como una pasada sobre 200 000 rutas puede costar bastante más que el
/// freno mínimo, el freno de verdad es proporcional a lo que costó la última:
/// así el ranker nunca se queda con más de una fracción del tiempo del bucle,
/// por grande que sea el árbol. En un árbol pequeño la pasada no se nota y
/// manda `RANK_THROTTLE`.
pub const RANK_DUTY: u32 = 4;

// --- Operaciones de archivo -------------------------------------------------

/// Cada cuánto puede el hilo de una operación mandar un aviso de progreso.
/// Copiar un árbol de miles de archivos reportaría uno por archivo y llenaría
/// el canal de avisos que nadie llega a dibujar.
pub const PROGRESS_THROTTLE: Duration = Duration::from_millis(100);

// --- Pesos de las carpetas --------------------------------------------------

/// Cuántos hilos calculan pesos de carpeta a la vez. El paralelismo es entre
/// trabajos, no dentro de uno: cada hilo recorre su carpeta secuencialmente,
/// y que el grupo sea pequeño es lo que evita saturar un disco externo con
/// E/S aleatoria.
pub const SIZE_WORKERS: usize = 4;

/// Filas de más allá del viewport cuyo peso se pide por adelantado, para que
/// desplazarse una fila no deje un hueco sin calcular.
pub const SIZE_MARGIN: usize = 10;
