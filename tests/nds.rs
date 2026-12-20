use ds_core::nds::Nds;

fn rom_minima(arm9: &[u32], arm7: &[u32]) -> Vec<u8> {
    let mut r = vec![0u8; 0x10000];
    let w = |r: &mut Vec<u8>, o: usize, v: u32| r[o..o + 4].copy_from_slice(&v.to_le_bytes());
    r[0..8].copy_from_slice(b"PRUEBA\0\0");
    w(&mut r, 0x20, 0x4000);
    w(&mut r, 0x24, 0x0200_0000);
    w(&mut r, 0x28, 0x0200_0000);
    w(&mut r, 0x2C, (arm9.len() * 4) as u32);
    w(&mut r, 0x30, 0x8000);
    w(&mut r, 0x34, 0x0238_0000);
    w(&mut r, 0x38, 0x0238_0000);
    w(&mut r, 0x3C, (arm7.len() * 4) as u32);
    for (i, v) in arm9.iter().enumerate() {
        w(&mut r, 0x4000 + i * 4, *v);
    }
    for (i, v) in arm7.iter().enumerate() {
        w(&mut r, 0x8000 + i * 4, *v);
    }
    r
}

#[test]
fn dibuja_en_modo_framebuffer_de_vram() {
    let arm9 = [
        0xE3A00301u32, // mov r0,#0x04000000
        0xE3A01C82,    // mov r1,#0x8200
        0xE3811003,    // orr r1,r1,#3
        0xE2802C03,    // add r2,r0,#0x300
        0xE1C210B4,    // strh r1,[r2,#4]   POWCNT1
        0xE3A01080,    // mov r1,#0x80
        0xE5C01240,    // strb r1,[r0,#0x240] VRAMCNT_A = habilitado, LCDC
        0xE3A01802,    // mov r1,#0x20000
        0xE5801000,    // str r1,[r0]        DISPCNT = modo 2 (VRAM)
        0xE3A03668,    // mov r3,#0x06800000
        0xE3A04000,    // mov r4,#0
        0xE0C340B2,    // loop: strh r4,[r3],#2
        0xE2844001,    // add r4,r4,#1
        0xE3540B18,    // cmp r4,#0x6000
        0x1AFFFFFB,    // bne loop
        0xEAFFFFFE,    // b .
    ];
    let arm7 = [0xEAFFFFFEu32];
    let mut nds = Nds::nuevo();
    nds.cargar(rom_minima(&arm9, &arm7)).unwrap();
    nds.cuadro();
    nds.cuadro();
    let img = nds.imagen_superior();
    // el píxel n vale el color BGR555 «n»: n=0 negro, n=1 rojo mínimo, n=32 verde mínimo
    assert_eq!(img[0], 0xFF00_0000);
    assert_eq!(img[1] & 0xFF, 8); // R = 1 → 1<<3 | 1>>2 = 8
    assert_eq!((img[32] >> 8) & 0xFF, 8);
    assert_eq!(img[255] & 0xFF, 0xFF); // n=255 → R=31
}
