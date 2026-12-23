//! Interfaz para el navegador (WebAssembly). Una sola instancia global: el emulador corre en un solo hilo.

use crate::nds::Nds;

static mut MAQUINA: Option<Nds> = None;
static mut ENTRADA: Vec<u8> = Vec::new();
static mut ERROR: Vec<u8> = Vec::new();

#[allow(static_mut_refs)]
fn m() -> Option<&'static mut Nds> {
    unsafe { MAQUINA.as_mut() }
}

/// Reserva `n` bytes para que JavaScript copie la ROM ahí; devuelve el puntero.
#[no_mangle]
#[allow(static_mut_refs)]
pub extern "C" fn ds_reservar(n: usize) -> *mut u8 {
    unsafe {
        ENTRADA = vec![0u8; n];
        ENTRADA.as_mut_ptr()
    }
}

/// Crea la máquina con la ROM copiada por `ds_reservar`. Devuelve 1 si arrancó; si no, el motivo queda en `ds_error`.
#[no_mangle]
#[allow(static_mut_refs)]
pub extern "C" fn ds_iniciar() -> u32 {
    unsafe {
        let rom = std::mem::take(&mut ENTRADA);
        let mut n = Nds::nuevo();
        match n.cargar(rom) {
            Ok(()) => {
                MAQUINA = Some(n);
                ERROR.clear();
                1
            }
            Err(e) => {
                ERROR = e.into_bytes();
                0
            }
        }
    }
}

#[no_mangle]
#[allow(static_mut_refs)]
pub extern "C" fn ds_error() -> *const u8 {
    unsafe { ERROR.as_ptr() }
}
#[no_mangle]
#[allow(static_mut_refs)]
pub extern "C" fn ds_error_largo() -> usize {
    unsafe { ERROR.len() }
}

#[no_mangle]
pub extern "C" fn ds_cuadro() {
    if let Some(n) = m() {
        n.cuadro();
    }
}

/// 0 = no dibuja (solo emula): para saltar el dibujo cuando el navegador va atrasado.
#[no_mangle]
pub extern "C" fn ds_dibujar(v: u32) {
    if let Some(n) = m() {
        n.sis.sin_dibujo = v == 0;
    }
}

/// Teclas activas: bit0 A, 1 B, 2 Select, 3 Start, 4 Derecha, 5 Izquierda, 6 Arriba, 7 Abajo, 8 R, 9 L, 10 X, 11 Y.
#[no_mangle]
pub extern "C" fn ds_teclas(t: u32) {
    if let Some(n) = m() {
        n.teclas(t as u16);
    }
}

/// Toque en la pantalla inferior (coordenadas 0..255 × 0..191). `activo` = 0 suelta el lápiz.
#[no_mangle]
pub extern "C" fn ds_toque(x: u32, y: u32, activo: u32) {
    if let Some(n) = m() {
        n.toque(if activo != 0 { Some((x.min(255) as u16, y.min(191) as u16)) } else { None });
    }
}

#[no_mangle]
pub extern "C" fn ds_imagen_arriba() -> *const u8 {
    m().map(|n| n.imagen_superior().as_ptr() as *const u8).unwrap_or(std::ptr::null())
}
#[no_mangle]
pub extern "C" fn ds_imagen_abajo() -> *const u8 {
    m().map(|n| n.imagen_inferior().as_ptr() as *const u8).unwrap_or(std::ptr::null())
}
/// Resolución interna del 3D: 1 = nativa, 2 = alta definición (512×384).
#[no_mangle]
pub extern "C" fn ds_hd(e: u32) {
    if let Some(n) = m() {
        n.sis.gx.fijar_escala((e as usize).clamp(1, 2));
    }
}
/// Activa (1) o apaga (0) las imágenes ampliadas ×2 con suavizado de píxeles (512×384, una por pantalla).
#[no_mangle]
pub extern "C" fn ds_filtro(on: u32) {
    if let Some(n) = m() {
        let tam = if on != 0 { 512 * 384 } else { 0 };
        n.sis.hd_a = vec![0; tam];
        n.sis.hd_b = vec![0; tam];
    }
}
/// Imagen ampliada de la pantalla de arriba (1) o de abajo (0), o nulo si el filtro está apagado.
#[no_mangle]
pub extern "C" fn ds_filtro_imagen(arriba: u32) -> *const u8 {
    m().map(|n| {
        let a_arriba = n.a_arriba();
        let v = if (arriba != 0) == a_arriba { &n.sis.hd_a } else { &n.sis.hd_b };
        if v.is_empty() { std::ptr::null() } else { v.as_ptr() as *const u8 }
    })
    .unwrap_or(std::ptr::null())
}
/// Activa (1) o apaga (0) la exportación de la escena 3D para dibujarla en la GPU.
#[no_mangle]
pub extern "C" fn ds_gpu(on: u32) {
    if let Some(n) = m() {
        if on == 0 {
            n.sis.gx_completar();
        }
        n.sis.gx.malla.activar(on != 0);
    }
}
/// Panorámico (1/0): el juego conserva los objetos que quedan a los lados del cuadro original.
#[no_mangle]
pub extern "C" fn ds_panoramico(on: u32) {
    if let Some(n) = m() {
        n.sis.gx.panoramico = on != 0;
    }
}
/// Datos de la escena visible: 0 vértices, 1 lotes, 2 información, 3 texturas nuevas (tabla), 4 sus datos, 5 máscara del 3D, 6 capa que se suma al 3D.
#[no_mangle]
pub extern "C" fn ds_gpu_ptr(que: u32) -> *const u8 {
    m().map(|n| {
        let g = &n.sis.gx.malla;
        match que {
            0 => g.visible.verts.as_ptr() as *const u8,
            1 => g.visible.lotes.as_ptr() as *const u8,
            2 if !g.visible.info.is_empty() => g.visible.info.as_ptr() as *const u8,
            3 => g.tex_info.as_ptr() as *const u8,
            4 => g.tex_datos.as_ptr(),
            5 => g.mascara.as_ptr(),
            6 => g.capa.as_ptr() as *const u8,
            _ => std::ptr::null(),
        }
    })
    .unwrap_or(std::ptr::null())
}
/// Cantidad de texturas nuevas pendientes de copiar.
#[no_mangle]
pub extern "C" fn ds_gpu_texturas() -> u32 {
    m().map(|n| (n.sis.gx.malla.tex_info.len() / crate::malla::POR_TEXTURA) as u32).unwrap_or(0)
}
/// El navegador ya copió las texturas nuevas.
#[no_mangle]
pub extern "C" fn ds_gpu_texturas_listas() {
    if let Some(n) = m() {
        n.sis.gx.malla.tex_info.clear();
        n.sis.gx.malla.tex_datos.clear();
    }
}
/// 1 si la pantalla de arriba es la del motor A (la que lleva el 3D).
#[no_mangle]
pub extern "C" fn ds_a_arriba() -> u32 {
    m().map(|n| n.a_arriba() as u32).unwrap_or(1)
}
// --- Estados guardados (estado.rs)
static mut FOTO: Vec<u8> = Vec::new();

/// Toma una foto de la consola y devuelve su largo; los bytes quedan en `ds_foto_ptr` hasta `ds_foto_soltar`.
#[no_mangle]
#[allow(static_mut_refs)]
pub extern "C" fn ds_foto_tomar() -> usize {
    unsafe {
        FOTO = m().map(|n| n.guardar_estado()).unwrap_or_default();
        FOTO.len()
    }
}
#[no_mangle]
#[allow(static_mut_refs)]
pub extern "C" fn ds_foto_ptr() -> *const u8 {
    unsafe { FOTO.as_ptr() }
}
#[no_mangle]
pub extern "C" fn ds_foto_soltar() {
    unsafe { FOTO = Vec::new() }
}
/// Vuelve al estado copiado en `ds_reservar`. Devuelve 1 si se pudo; si no, el motivo queda en `ds_error` y el juego sigue igual.
#[no_mangle]
#[allow(static_mut_refs)]
pub extern "C" fn ds_foto_cargar() -> u32 {
    unsafe {
        let d = std::mem::take(&mut ENTRADA);
        match m().map_or(Err("no hay un juego abierto"), |n| n.cargar_estado(&d)) {
            Ok(()) => 1,
            Err(e) => {
                ERROR = e.as_bytes().to_vec();
                0
            }
        }
    }
}

// --- Generador de código (jit.rs). Entre cuadro y cuadro, el navegador pregunta `ds_jit_tabla()`; si no es 0: agranda la tabla hasta
//     ahí si hace falta, llama a `ds_jit_armar()`, instancia los bytes de `ds_jit_modulo()` con { e: exports } y avisa con `ds_jit_listo(serie)`.
/// Lo enciende o lo apaga (0). `libre` = largo actual de la tabla de funciones: desde ahí se agregan las nuevas.
#[no_mangle]
pub extern "C" fn ds_jit(on: u32, libre: u32) {
    if let Some(n) = m() {
        n.sis.jit_activar(on != 0, libre);
    }
}
#[no_mangle]
pub extern "C" fn ds_jit_tabla() -> u32 {
    m().map(|n| n.sis.jit.pide_tabla()).unwrap_or(0)
}
/// Arma el módulo con las traducciones pendientes. Devuelve su largo en bytes.
#[no_mangle]
pub extern "C" fn ds_jit_armar() -> u32 {
    m().map(|n| {
        n.sis.jit_armar();
        n.sis.jit.modulo.len() as u32
    })
    .unwrap_or(0)
}
#[no_mangle]
pub extern "C" fn ds_jit_modulo() -> *const u8 {
    m().map(|n| n.sis.jit.modulo.as_ptr()).unwrap_or(std::ptr::null())
}
/// Número del módulo recién armado: hay que devolverlo en `ds_jit_listo`.
#[no_mangle]
pub extern "C" fn ds_jit_serie() -> u32 {
    m().map(|n| n.sis.jit.serie).unwrap_or(0)
}
/// El módulo `serie` ya está instanciado: sus trazas entran en uso.
#[no_mangle]
pub extern "C" fn ds_jit_listo(serie: u32) {
    if let Some(n) = m() {
        n.sis.jit_listo(serie);
    }
}
/// Pausa (1) o retoma (0) el uso de lo traducido, sin descartarlo.
#[no_mangle]
pub extern "C" fn ds_jit_pausa(si: u32) {
    if let Some(n) = m() {
        n.sis.jit.en_pausa = si != 0;
    }
}
/// Trazas en uso desde que se encendió.
#[no_mangle]
pub extern "C" fn ds_jit_hechas() -> u32 {
    m().map(|n| n.sis.jit.hechas).unwrap_or(0)
}
/// Resumen del estado completo (procesadores, memorias, imagen): dos motores en el mismo punto dan el mismo número.
#[no_mangle]
pub extern "C" fn ds_huella(que: u32) -> u32 {
    m().map(|n| {
        let mezclar = |d: &[u8]| d.chunks(4).fold(0x811C_9DC5u32, |h, b| b.iter().fold(h, |h, &x| (h ^ x as u32).wrapping_mul(0x0100_0193)));
        let regs = |c: &crate::Cpu| c.r.iter().chain([&c.cpsr]).fold(0u32, |h, &x| (h.rotate_left(5) ^ x).wrapping_mul(0x9E37_79B1));
        match que {
            0 => regs(&n.c9),
            1 => regs(&n.c7),
            2 => mezclar(&n.sis.ram),
            3 => mezclar(&n.sis.vram),
            4 => mezclar(&n.sis.wram) ^ mezclar(&n.sis.wram7).rotate_left(1) ^ mezclar(&n.sis.itcm).rotate_left(2) ^ mezclar(&n.sis.dtcm).rotate_left(3),
            _ => n.sis.video.a.iter().chain(&n.sis.video.b).fold(0u32, |h, &x| (h ^ x).wrapping_mul(0x0100_0193)),
        }
    })
    .unwrap_or(0)
}
#[no_mangle]
pub extern "C" fn ds_ancho() -> u32 {
    256
}
#[no_mangle]
pub extern "C" fn ds_alto() -> u32 {
    192
}

/// Estado interno para diagnóstico: 0 pc9, 1 pc7, 2 cpsr9, 3 cpsr7, 4 dispcnt A, 5 dispcnt B, 6 powcnt, 7 ime9, 8 ie9, 9 if9.
#[no_mangle]
pub extern "C" fn ds_estado(i: u32) -> u32 {
    match m() {
        None => 0,
        Some(n) => match i {
            0 => n.c9.r[15].wrapping_sub(8),
            1 => n.c7.r[15].wrapping_sub(8),
            2 => n.c9.cpsr,
            3 => n.c7.cpsr,
            4 => n.sis.io9[0] as u32 | (n.sis.io9[1] as u32) << 8 | (n.sis.io9[2] as u32) << 16 | (n.sis.io9[3] as u32) << 24,
            5 => n.sis.io9[0x1000] as u32 | (n.sis.io9[0x1001] as u32) << 8 | (n.sis.io9[0x1002] as u32) << 16 | (n.sis.io9[0x1003] as u32) << 24,
            6 => n.sis.powcnt1 as u32,
            7 => n.sis.ime[0],
            8 => n.sis.ie[0],
            _ => n.sis.iff[0],
        },
    }
}

/// Audio: muestras de 16 bits estéreo (izquierda, derecha, …) generadas desde la última vez que se vaciaron.
#[no_mangle]
pub extern "C" fn ds_audio_ptr() -> *const i16 {
    m().map_or(std::ptr::null(), |n| n.sis.audio.salida.as_ptr())
}
/// Cuántos valores i16 hay en la cola de audio (dos por muestra).
#[no_mangle]
pub extern "C" fn ds_audio_n() -> usize {
    m().map_or(0, |n| n.sis.audio.salida.len())
}
#[no_mangle]
pub extern "C" fn ds_audio_vaciar() {
    if let Some(n) = m() {
        n.sis.audio.salida.clear();
    }
}

/// Fija la fecha y hora que lee el juego (año de 2 dígitos, mes, día, día de la semana 0 = domingo, hora, minutos, segundos).
#[no_mangle]
pub extern "C" fn ds_fijar_hora(a: u32, mes: u32, d: u32, dow: u32, h: u32, mi: u32, s: u32) {
    if let Some(n) = m() {
        n.sis.rtc.fecha = Some([a % 100, mes, d, dow % 7, h % 24, mi % 60, s % 60]);
    }
}

/// Memoria de guardado del cartucho (para guardarla de forma permanente en el navegador).
#[no_mangle]
pub extern "C" fn ds_guardado_ptr() -> *const u8 {
    m().map_or(std::ptr::null(), |n| n.sis.guardado.datos.as_ptr())
}
#[no_mangle]
pub extern "C" fn ds_guardado_largo() -> usize {
    m().map_or(0, |n| n.sis.guardado.datos.len())
}
/// Copia una partida guardada antes (`n` bytes en la zona reservada con `ds_reservar`) a la memoria del cartucho.
#[no_mangle]
#[allow(static_mut_refs)]
pub extern "C" fn ds_guardado_cargar(n: usize) {
    if let Some(m) = m() {
        let origen = unsafe { &ENTRADA };
        if n > m.sis.guardado.datos.len() {
            m.sis.guardado.ampliar_eeprom();
        }
        let k = n.min(origen.len()).min(m.sis.guardado.datos.len());
        m.sis.guardado.datos[..k].copy_from_slice(&origen[..k]);
    }
}
