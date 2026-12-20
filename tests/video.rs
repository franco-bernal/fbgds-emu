use ds_core::nds::Nds;
use ds_core::sistema::Bus9;
use ds_core::Bus;

const ROJO: u32 = 0xFF00_00FF; // BGR555 0x001F → R=31
fn nds() -> Nds {
    let mut n = Nds::nuevo();
    n.cargada = true;
    n
}
fn w16(n: &mut Nds, a: u32, v: u16) {
    Bus9(&mut n.sis).escribir16(a, v);
}
fn w8(n: &mut Nds, a: u32, v: u8) {
    Bus9(&mut n.sis).escribir8(a, v);
}

#[test]
fn fondo_de_texto_4bpp() {
    let mut n = nds();
    w8(&mut n, 0x0400_0240, 0x81); // VRAMCNT_A: fondo del motor A en 0x06000000
    w16(&mut n, 0x0500_0002, 0x001F); // paleta de fondos, color 1 = rojo
    // baldosa 1 (4 bpp): todos los píxeles con el color 1
    for i in 0..32 {
        n.sis.vram[0x20 + i] = 0x11;
    }
    // mapa en el bloque 1 (0x800): entrada (0,0) = baldosa 1
    n.sis.vram[0x800] = 1;
    w16(&mut n, 0x0400_0008, 0x0100); // BG0CNT: bloque de mapa 1, baldosas en bloque 0
    n.sis.io9[0] = 0x00;
    w16(&mut n, 0x0400_0000, 0x0100); // DISPCNT bajo: BG0
    w16(&mut n, 0x0400_0002, 0x0001); // DISPCNT alto: modo de pantalla 1 (gráficos)
    n.sis.video_inicio_cuadro();
    n.sis.video_linea(0);
    let img = &n.sis.video.a;
    assert_eq!(img[0], ROJO, "píxel (0,0) debe ser rojo: {:08x}", img[0]);
    assert_eq!(img[7], ROJO);
    assert_ne!(img[8], ROJO, "la baldosa vecina está vacía");
}

#[test]
fn modo_apagado_es_blanco() {
    let mut n = nds();
    n.sis.video_linea(0);
    assert_eq!(n.sis.video.a[0], 0xFFFF_FFFF);
}

#[test]
fn sprite_de_8x8() {
    let mut n = nds();
    w8(&mut n, 0x0400_0240, 0x82); // VRAMCNT_A: objetos del motor A
    w16(&mut n, 0x0500_0202, 0x001F); // paleta de objetos, color 1 = rojo
    for i in 0..32 {
        n.sis.vram[i] = 0x11; // baldosa 0 de objetos
    }
    // OAM 0: atributos (y=0, forma cuadrada, 8x8), x=4, baldosa 0
    w16(&mut n, 0x0700_0000, 0x0000);
    w16(&mut n, 0x0700_0002, 0x0004);
    w16(&mut n, 0x0700_0004, 0x0000);
    // el resto de objetos desactivados
    for i in 1..128 {
        w16(&mut n, 0x0700_0000 + i * 8, 0x0200);
    }
    w16(&mut n, 0x0400_0000, 0x1000); // objetos activos
    w16(&mut n, 0x0400_0002, 0x0001);
    n.sis.video_inicio_cuadro();
    n.sis.video_linea(0);
    let img = &n.sis.video.a;
    assert_eq!(img[4], ROJO, "el sprite empieza en x=4: {:08x}", img[4]);
    assert_eq!(img[11], ROJO);
    assert_ne!(img[12], ROJO);
}
