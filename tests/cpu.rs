use ds_core::{Bus, Cpu};

struct Ram {
    m: Vec<u8>,
    cp15: Vec<(u32, u32, u32, u32)>,
}
impl Ram {
    fn nueva() -> Ram {
        Ram { m: vec![0; 1 << 20], cp15: vec![] }
    }
    fn arm(&mut self, dir: u32, ops: &[u32]) {
        for (i, o) in ops.iter().enumerate() {
            self.escribir32(dir + 4 * i as u32, *o);
        }
    }
    fn thumb(&mut self, dir: u32, ops: &[u16]) {
        for (i, o) in ops.iter().enumerate() {
            self.escribir16(dir + 2 * i as u32, *o);
        }
    }
}
impl Bus for Ram {
    fn leer8(&mut self, d: u32) -> u8 { self.m[(d & 0xFFFFF) as usize] }
    fn leer16(&mut self, d: u32) -> u16 { self.leer8(d) as u16 | (self.leer8(d + 1) as u16) << 8 }
    fn leer32(&mut self, d: u32) -> u32 { self.leer16(d) as u32 | (self.leer16(d + 2) as u32) << 16 }
    fn escribir8(&mut self, d: u32, v: u8) { self.m[(d & 0xFFFFF) as usize] = v }
    fn escribir16(&mut self, d: u32, v: u16) { self.escribir8(d, v as u8); self.escribir8(d + 1, (v >> 8) as u8) }
    fn escribir32(&mut self, d: u32, v: u32) { self.escribir16(d, v as u16); self.escribir16(d + 2, (v >> 16) as u16) }
    fn cp15_leer(&mut self, cn: u32, cm: u32, op2: u32) -> u32 { 0x4100_0000 | cn << 8 | cm << 4 | op2 }
    fn cp15_escribir(&mut self, cn: u32, cm: u32, op2: u32, v: u32) { self.cp15.push((cn, cm, op2, v)) }
}

fn correr(v5: bool, ram: &mut Ram, pasos: usize) -> Cpu {
    let mut c = Cpu::nuevo(v5, 0);
    c.cpsr = 0x1F;
    c.r[15] = 8;
    for _ in 0..pasos {
        c.ejecutar(ram);
    }
    c
}

#[test]
fn aritmetica_y_saltos() {
    let mut r = Ram::nueva();
    // MOV r0,#5 ; MOV r1,#0xFF ; ADD r2,r0,r1 ; SUBS r3,r0,#5 ; B +0 salta la instrucción siguiente (r4 queda en 0)
    r.arm(0, &[0xE3A0_0005, 0xE3A0_10FF, 0xE080_2001, 0xE250_3005, 0xEA00_0000, 0xE3A0_4001, 0xE3A0_5002]);
    let c = correr(false, &mut r, 6);
    assert_eq!(c.r[2], 0x104);
    assert_eq!(c.r[3], 0);
    assert_eq!(c.cpsr & (1 << 30), 1 << 30); // Z
    assert_eq!(c.r[4], 0);
    assert_eq!(c.r[5], 2);
}

#[test]
fn clz_y_qadd() {
    let mut r = Ram::nueva();
    // MOV r1,#0x10 ; CLZ r3,r1 ; LDR-like: MOV r1,#0x7F000000 ; ADD r2,r1,r1 -> QADD r0,r1,r1
    r.arm(0, &[0xE3A0_1010, 0xE16F_3F11, 0xE3A0_147F, 0xE101_0051]);
    let c = correr(true, &mut r, 4);
    assert_eq!(c.r[3], 27);
    // 0x7F000000 + 0x7F000000 desborda: satura a 0x7FFFFFFF y activa Q
    assert_eq!(c.r[0], 0x7FFF_FFFF);
    assert_ne!(c.cpsr & (1 << 27), 0);
}

#[test]
fn multiplicaciones_de_16_bits() {
    let mut r = Ram::nueva();
    // r1 = 0xFFFE0003 (arriba -2, abajo 3) ; r2 = 0x00050007 (arriba 5, abajo 7)
    // SMULBB r0 = 3*7 ; SMULTB r4 = -2*7 ; SMULBT r5 = 3*5
    r.arm(0, &[0xE3A0_14FF, 0xE381_18FE, 0xE381_1003, 0xE3A0_2805, 0xE382_2007, 0xE160_0281, 0xE164_02A1, 0xE165_02C1]);
    let c = correr(true, &mut r, 8);
    assert_eq!(c.r[1], 0xFFFE_0003);
    assert_eq!(c.r[2], 0x0005_0007);
    assert_eq!(c.r[0] as i32, 21);
    assert_eq!(c.r[4] as i32, -14);
    assert_eq!(c.r[5] as i32, 15);
}

#[test]
fn blx_y_cambio_a_thumb() {
    let mut r = Ram::nueva();
    // 0x00: MOV r0,#0x41 (dirección thumb 0x40 con bit 0) ; BX r0 -> THUMB en 0x40
    r.arm(0, &[0xE3A0_0041, 0xE12F_FF10]);
    // THUMB en 0x40: MOV r1,#9 ; ADD r1,#1 ; BX lr-less: MOV r2,#7
    r.thumb(0x40, &[0x2109, 0x3101, 0x2207]);
    let c = correr(true, &mut r, 5);
    assert_eq!(c.r[1], 10);
    assert_eq!(c.r[2], 7);
    assert_ne!(c.cpsr & 0x20, 0);
}

#[test]
fn ldrd_strd() {
    let mut r = Ram::nueva();
    // MOV r0,#0x100 ; MOV r2,#0x11 ; MOV r3,#0x22 ; STRD r2,[r0] ; LDRD r4,[r0]
    r.arm(0, &[0xE3A0_0C01, 0xE3A0_2011, 0xE3A0_3022, 0xE1C0_20F0, 0xE1C0_40D0]);
    let c = correr(true, &mut r, 5);
    assert_eq!(c.r[4], 0x11);
    assert_eq!(c.r[5], 0x22);
}

#[test]
fn cp15() {
    let mut r = Ram::nueva();
    // MOV r0,#0x55 ; MCR p15,0,r0,c1,c0,0 ; MRC p15,0,r1,c0,c0,0
    r.arm(0, &[0xE3A0_0055, 0xEE01_0F10, 0xEE10_1F10]);
    let c = correr(true, &mut r, 3);
    assert_eq!(r.cp15, vec![(1, 0, 0, 0x55)]);
    assert_eq!(c.r[1], 0x4100_0000);
}

#[test]
fn ldr_pc_cambia_a_thumb_en_v5_y_no_en_v4() {
    // MOV r0,#0x100 ; LDR pc,[r0] con [0x100] = 0x41 -> v5 va a THUMB 0x40; v4 queda en ARM
    for v5 in [true, false] {
        let mut r = Ram::nueva();
        r.arm(0, &[0xE3A0_0C01, 0xE590_F000]);
        r.escribir32(0x100, 0x41);
        let c = correr(v5, &mut r, 2);
        assert_eq!(c.cpsr & 0x20 != 0, v5);
    }
}
