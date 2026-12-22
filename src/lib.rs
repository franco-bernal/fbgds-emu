//! ds-core: motor propio de Nintendo DS (Rust, sin dependencias, pensado para WebAssembly).
//! Etapa 1: los dos procesadores (ARM9 = ARMv5TE y ARM7 = ARMv4T) con un bus abstracto.

pub mod bus;
mod backup;
pub mod audio;
mod bios;
mod boot;
mod cart;
mod cpu;
pub mod gx;
pub mod malla;
mod io;
mod rtc;
pub mod sistema;
mod video;
pub mod nds;
#[cfg(target_arch = "wasm32")]
mod web;

pub use bus::Bus;

/// Un procesador ARM. `v5` activa las instrucciones de ARMv5TE (ARM9). `base_vectores` es la dirección de la tabla de excepciones.
pub struct Cpu {
    pub r: [u32; 16],
    pub cpsr: u32,
    pub spsr: [u32; 6],
    pub sp_banco: [u32; 6],
    pub lr_banco: [u32; 6],
    pub fiq_r: [u32; 5],
    pub usr_r: [u32; 5],
    pub saltado: bool,
    /// El último salto fue hacia atrás y corto (posible bucle de espera).
    pub atras: bool,
    /// Dentro de una espera IntrWait/VBlankIntrWait (las repeticiones no vuelven a descartar la bandera).
    pub esperando: bool,
    pub detenido: bool,
    pub ciclos_paso: u32,
    pub v5: bool,
    pub base_vectores: u32,
    /// Instrucciones que el procesador debe «esperar» (la llamada WaitByLoop de la BIOS consume tiempo real).
    pub pausa: u32,
}

impl Cpu {
    pub fn nuevo(v5: bool, base_vectores: u32) -> Cpu {
        Cpu {
            r: [0; 16],
            cpsr: 0xD3, // modo supervisor, IRQ y FIQ desactivadas
            spsr: [0; 6],
            sp_banco: [0; 6],
            lr_banco: [0; 6],
            fiq_r: [0; 5],
            usr_r: [0; 5],
            saltado: false,
            atras: false,
            esperando: false,
            detenido: false,
            ciclos_paso: 0,
            v5,
            base_vectores,
            pausa: 0,
        }
    }

    /// Entrada a una excepción: modo nuevo, dirección de retorno en LR y salto al vector.
    pub(crate) fn entrar_excepcion(&mut self, modo: u32, vector: u32, retorno: u32, bloquear_fiq: bool) {
        let viejo = self.cpsr;
        self.cambiar_modo_pub(modo);
        self.cpsr = (viejo & !0x3F) | modo | 0x80 | if bloquear_fiq { 0x40 } else { 0 };
        let i = crate::cpu::indice_modo_pub(modo);
        self.spsr[i] = viejo;
        self.r[14] = retorno;
        self.r[15] = self.base_vectores.wrapping_add(vector).wrapping_add(8);
        self.detenido = false;
    }
}

/// ¿Está activa la variable de depuración `nombre`? (se lee el entorno una sola vez; en el navegador nunca)
#[cfg(not(target_arch = "wasm32"))]
pub fn traza(nombre: &str) -> bool {
    use std::sync::OnceLock;
    static ACTIVAS: OnceLock<Vec<String>> = OnceLock::new();
    ACTIVAS.get_or_init(|| std::env::vars().map(|(k, _)| k).filter(|k| k.starts_with("TRAZA_")).collect()).iter().any(|k| k == nombre)
}
#[cfg(target_arch = "wasm32")]
pub fn traza(_nombre: &str) -> bool {
    false
}

#[cfg(not(target_arch = "wasm32"))]
pub use std::time::Instant as Reloj;
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Copy)]
pub struct Reloj;
#[cfg(target_arch = "wasm32")]
impl Reloj {
    #[inline(always)]
    pub fn now() -> Reloj { Reloj }
    #[inline(always)]
    pub fn elapsed(&self) -> std::time::Duration { std::time::Duration::ZERO }
}
#[cfg(target_arch = "wasm32")]
impl std::ops::Sub for Reloj {
    type Output = std::time::Duration;
    fn sub(self, _o: Reloj) -> std::time::Duration { std::time::Duration::ZERO }
}
