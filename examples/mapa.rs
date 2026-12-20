use ds_core::nds::Nds;
use ds_core::sistema::Bus9;
use ds_core::Bus;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    for f in 0..2600u32 { n.toque(if f % 120 < 10 { Some((24, 146)) } else { None }); n.cuadro(); }
    let r16 = |n: &Nds, o: usize| u16::from_le_bytes([n.sis.io9[o], n.sis.io9[o + 1]]);
    println!("BG1 HOFS={} VOFS={}", r16(&n, 0x14), r16(&n, 0x16));
    let mut b = Bus9(&mut n.sis);
    println!("mapa (pantalla 0 en 0x0600C000), filas 10..24, columnas 0..16:");
    for y in 10..24u32 {
        let mut l = String::new();
        for x in 0..16u32 { let e = b.leer16(0x0600_C000 + (y * 32 + x) * 2); l += &format!("{:04x} ", e); }
        println!("{}", l);
    }
    // contenido de dos baldosas distintas del mapa (256 colores = 64 bytes)
    let e = b.leer16(0x0600_C000 + (20 * 32 + 1) * 2) & 0x3FF;
    println!("baldosa {} :", e);
    for fila in 0..8u32 { let mut l = String::new(); for c in 0..8u32 { l += &format!("{:02x} ", b.leer8(0x0600_8000 + e as u32 * 64 + fila * 8 + c)); } println!("{}", l); }
}
