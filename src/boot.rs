//! Arranque directo de un `.nds` (sin BIOS de Nintendo): copia los programas, prepara la memoria y los procesadores.

use crate::sistema::{Bus7, Bus9, Sistema};
use crate::{Bus, Cpu};

/// Ajustes de usuario (zona de 0x100 bytes de la memoria flash del firmware).
fn ajustes_usuario() -> [u8; 0x100] {
    let mut a = [0u8; 0x100];
    a[0] = 5; // versión
    a[2] = 7; // color favorito
    a[3] = 1; // mes de nacimiento
    a[4] = 1; // día
    // apodo "Jugador" en UTF-16
    for (i, c) in "Jugador".encode_utf16().enumerate() {
        a[6 + i * 2] = c as u8;
        a[7 + i * 2] = (c >> 8) as u8;
    }
    a[0x1A] = 7;
    // calibración táctil: ADC (0,0) ↔ pantalla (0,0); ADC (0xFF0,0xBF0) ↔ pantalla (255,191)
    let cal: [u8; 12] = [0, 0, 0, 0, 0, 0, 0xF0, 0x0F, 0xF0, 0x0B, 255, 191];
    a[0x58..0x58 + 12].copy_from_slice(&cal);
    a[0x64] = 0x01; // idioma: inglés
    a[0x65] = 0x00;
    let crc = crc16(&a[0..0x70], 0xFFFF);
    a[0x72] = crc as u8;
    a[0x73] = (crc >> 8) as u8;
    a
}

/// CRC-16 de la consola (polinomio 0xA001). Varios juegos lo calculan por su cuenta y lo comparan, así que tiene que ser el estándar.
pub fn crc16(datos: &[u8], inicial: u16) -> u16 {
    datos.iter().fold(inicial, |crc, &b| (0..8).fold(crc ^ b as u16, |c, _| if c & 1 != 0 { c >> 1 ^ 0xA001 } else { c >> 1 }))
}

/// Contenido inicial de la memoria flash del firmware (256 KB): cabecera mínima y dos copias de los ajustes de usuario.
pub fn flash_inicial() -> Vec<u8> {
    let mut f = vec![0xFFu8; 0x40000];
    f[..0x200].fill(0);
    f[0x20] = 0xC0; // dirección de los ajustes de usuario: 0x7FC0 · 8 = 0x3FE00
    f[0x21] = 0x7F;
    f[0x1D] = 0xFF; // DS original
    let a = ajustes_usuario();
    f[0x3FE00..0x3FF00].copy_from_slice(&a);
    let mut b = a;
    b[0x70] = 1; // contador de actualización: la copia B es la «nueva»
    let crc = crc16(&b[0..0x70], 0xFFFF);
    b[0x72] = crc as u8;
    b[0x73] = (crc >> 8) as u8;
    f[0x3FF00..0x40000].copy_from_slice(&b);
    f
}

fn rd32(r: &[u8], o: usize) -> u32 {
    if o + 4 > r.len() {
        return 0;
    }
    u32::from_le_bytes([r[o], r[o + 1], r[o + 2], r[o + 3]])
}

/// Código de la BIOS mínima: vector de IRQ que llama a la rutina del juego y vuelve.
fn escribir_bios(sis: &mut Sistema) {
    let arm9: [u32; 9] = [
        0xE92D500F, // stmfd sp!,{r0-r3,r12,lr}
        0xEE190F11, // mrc p15,0,r0,c9,c1,0
        0xE1A00620, // mov r0,r0,lsr #12
        0xE1A00600, // mov r0,r0,lsl #12
        0xE2800901, // add r0,r0,#0x4000
        0xE28FE000, // add lr,pc,#0
        0xE510F004, // ldr pc,[r0,#-4]
        0xE8BD500F, // ldmfd sp!,{r0-r3,r12,lr}
        0xE25EF004, // subs pc,lr,#4
    ];
    for (i, w) in arm9.iter().enumerate() {
        let o = 0x18 + i * 4;
        sis.bios9[o..o + 4].copy_from_slice(&w.to_le_bytes());
    }
    let arm7: [u32; 6] = [
        0xE92D500F, // stmfd sp!,{r0-r3,r12,lr}
        0xE3A00301, // mov r0,#0x04000000
        0xE28FE000, // add lr,pc,#0
        0xE510F004, // ldr pc,[r0,#-4]
        0xE8BD500F, // ldmfd sp!,{r0-r3,r12,lr}
        0xE25EF004, // subs pc,lr,#4
    ];
    for (i, w) in arm7.iter().enumerate() {
        let o = 0x18 + i * 4;
        sis.bios7[o..o + 4].copy_from_slice(&w.to_le_bytes());
    }
    // los demás vectores quedan como «bucle infinito» (b .)
    for v in [0x00usize, 0x04, 0x0C, 0x10, 0x14] {
        sis.bios9[v..v + 4].copy_from_slice(&0xEAFFFFFEu32.to_le_bytes());
        sis.bios7[v..v + 4].copy_from_slice(&0xEAFFFFFEu32.to_le_bytes());
    }
}

fn fijar_pilas(c: &mut Cpu, sp_sys: u32, sp_irq: u32, sp_svc: u32) {
    // índices de banco: 0 usuario/sistema, 2 IRQ, 3 supervisor
    c.sp_banco[0] = sp_sys;
    c.sp_banco[2] = sp_irq;
    c.sp_banco[3] = sp_svc;
    c.cpsr = 0x1F;
    c.r[13] = sp_sys;
}

/// Arranca desde la cabecera. Devuelve un error legible si la ROM no sirve.
pub fn arrancar(sis: &mut Sistema, c9: &mut Cpu, c7: &mut Cpu, rom: Vec<u8>) -> Result<(), String> {
    if rom.len() < 0x200 {
        return Err("El archivo es demasiado pequeño para ser una ROM de Nintendo DS (menos de 512 bytes).".into());
    }
    let (o9, e9, r9, t9) = (rd32(&rom, 0x20) as usize, rd32(&rom, 0x24), rd32(&rom, 0x28), rd32(&rom, 0x2C) as usize);
    let (o7, e7, r7, t7) = (rd32(&rom, 0x30) as usize, rd32(&rom, 0x34), rd32(&rom, 0x38), rd32(&rom, 0x3C) as usize);
    if o9 + t9 > rom.len() || o7 + t7 > rom.len() {
        return Err(format!(
            "La cabecera de la ROM apunta fuera del archivo (ARM9 {}+{} bytes, ARM7 {}+{}, tamaño {}). Puede estar incompleta o no ser una ROM .nds.",
            o9, t9, o7, t7, rom.len()
        ));
    }
    if !(0x0200_0000..0x0240_0000).contains(&r9) && t9 > 0 {
        return Err(format!("El programa ARM9 se carga en {:#x}, fuera de la memoria principal.", r9));
    }
    escribir_bios(sis);
    sis.rom = rom;
    // reparto de memoria al inicio: WRAM compartida toda para el ARM7 (como tras un reinicio)
    sis.wramcnt = 3;
    // copiar binarios
    {
        let mut b = Bus9(sis);
        for i in 0..t9 {
            let v = b.0.rom[o9 + i];
            b.escribir8(r9 + i as u32, v);
        }
    }
    {
        let mut b = Bus7(sis);
        for i in 0..t7 {
            let v = b.0.rom[o7 + i];
            b.escribir8(r7 + i as u32, v);
        }
    }
    // cabecera y datos de arranque en la memoria principal
    for i in 0..0x170usize {
        let v = sis.rom[i];
        sis.ram[0x3F_FE00 + i] = v;
    }
    let chip = 0x0000_0FC2u32;
    for base in [0x3F_F800usize, 0x3F_FC00] {
        sis.ram[base..base + 4].copy_from_slice(&chip.to_le_bytes());
        sis.ram[base + 4..base + 8].copy_from_slice(&chip.to_le_bytes());
    }
    let (hcrc, lcrc) = (crc16(&sis.rom[0..0x15E].to_vec(), 0xFFFF), rd32(&sis.rom, 0x15C));
    let _ = lcrc;
    sis.ram[0x3F_F808..0x3F_F80A].copy_from_slice(&hcrc.to_le_bytes());
    sis.ram[0x3F_FC40..0x3F_FC42].copy_from_slice(&1u16.to_le_bytes()); // indicador de arranque
    let aj = ajustes_usuario();
    sis.ram[0x3F_FC80..0x3F_FC80 + 0x70].copy_from_slice(&aj[..0x70]);
    sis.ram[0x3F_FF80..0x3F_FF84].copy_from_slice(&0u32.to_le_bytes());
    // procesadores
    *c9 = Cpu::nuevo(true, 0xFFFF_0000);
    *c7 = Cpu::nuevo(false, 0x0000_0000);
    // la BIOS real deja la DTCM activa; las pilas iniciales viven ahí
    sis.dtcm_base = 0x027E_0000;
    sis.dtcm_reg = 0x027E_0000 | 0x0A;
    sis.dtcm_activa = true;
    sis.remapear_mem();
    fijar_pilas(c9, 0x0300_2F7C, 0x0300_3F80, 0x0300_3FC0);
    fijar_pilas(c7, 0x0380_FD80, 0x0380_FF80, 0x0380_FFC0);
    c9.saltar(e9);
    c7.saltar(e7);
    c9.saltado = false;
    c7.saltado = false;
    // dos «saltar» ya dejan r15 listo; se anula el efecto de saltado
    // cache de instrucciones/datos activadas por defecto en el ARM9 de un juego: lo decide el propio juego vía CP15.
    sis.powcnt1 = 0x820F;
    Ok(())
}

#[cfg(test)]
mod pruebas {
    #[test]
    fn el_crc_es_el_estandar() {
        // valor de comprobación publicado del CRC-16/MODBUS
        assert_eq!(super::crc16(b"123456789", 0xFFFF), 0x4B37);
    }
}
