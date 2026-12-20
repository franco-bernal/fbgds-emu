use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    for f in 0..2600u32 {
        n.toque(if f % 120 < 10 { Some((24, 146)) } else { None });
        n.cuadro();
    }
    let d = u32::from_le_bytes([n.sis.io9[0], n.sis.io9[1], n.sis.io9[2], n.sis.io9[3]]);
    println!("DISPCNT A = {:08x}", d);
    for i in 0..4 { let o = 8 + i * 2; println!("BG{}CNT = {:04x}", i, u16::from_le_bytes([n.sis.io9[o], n.sis.io9[o + 1]])); }
    let bits: &[(&str, u32)] = &[("sin BG0", 1 << 8), ("sin BG1", 1 << 9), ("sin BG2", 1 << 10), ("sin BG3", 1 << 11), ("sin OBJ", 1 << 12)];
    for (nombre, b) in bits {
        let v = d & !b;
        n.sis.io9[0..4].copy_from_slice(&v.to_le_bytes());
        n.cuadro();
        let mut out = Vec::new();
        for px in n.imagen_superior().iter() { out.extend_from_slice(&px.to_le_bytes()); }
        let blancos = n.imagen_superior().iter().filter(|&&p| p != 0xFF000000).count();
        println!("{}: píxeles no negros arriba = {}", nombre, blancos);
        std::fs::write(format!("/tmp/capa_{}.raw", &nombre[4..]), out).unwrap();
        n.sis.io9[0..4].copy_from_slice(&d.to_le_bytes());
    }
    let tot = { n.cuadro(); n.imagen_superior().iter().filter(|&&p| p != 0xFF000000).count() };
    println!("completo: {}", tot);
}
