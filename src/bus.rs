//! Bus de memoria que ve un procesador. Cada procesador del DS (ARM9 y ARM7) tiene su propia vista del mapa de memoria.

pub trait Bus {
    fn leer8(&mut self, dir: u32) -> u8;
    fn leer16(&mut self, dir: u32) -> u16;
    fn leer32(&mut self, dir: u32) -> u32;
    /// Lectura de instrucciones: casi siempre caen en la misma página que la anterior.
    #[inline(always)]
    fn codigo16(&mut self, dir: u32) -> u16 {
        self.leer16(dir)
    }
    #[inline(always)]
    fn codigo32(&mut self, dir: u32) -> u32 {
        self.leer32(dir)
    }
    fn escribir8(&mut self, dir: u32, v: u8);
    fn escribir16(&mut self, dir: u32, v: u16);
    fn escribir32(&mut self, dir: u32, v: u32);
    /// Coprocesador 15 (solo ARM9): lectura. `Some` si el bus lo atiende.
    fn cp15_leer(&mut self, _cn: u32, _cm: u32, _op2: u32) -> u32 {
        0
    }
    fn cp15_escribir(&mut self, _cn: u32, _cm: u32, _op2: u32, _v: u32) {}
    /// BIOS de alto nivel: atiende una llamada SWI. Devuelve `true` si la resolvió.
    fn swi(&mut self, _cpu: &mut crate::Cpu, _n: u8) -> bool {
        false
    }
}
