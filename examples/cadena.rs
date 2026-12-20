use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).unwrap();
    let mut n = Nds::nuevo();
    n.cargar(rom.clone()).unwrap();
    n.depurar = true;
    n.parar_en = Some(u32::from_str_radix(&a[2], 16).unwrap());
    for _ in 0..400 { n.cuadro(); if n.parada { break; } }
    let log = n.sis.cart_log.clone();
    println!("{} lecturas B7", log.len());
    let mut visto = 0;
    for (i, &dir) in log.iter().enumerate() {
        if i % 8 != 0 { continue; }
        let b = &rom[dir as usize + 64..dir as usize + 80];
        let mut hits = Vec::new();
        for k in (0..n.sis.ram.len() - 16).step_by(4) { if &n.sis.ram[k..k + 16] == b { hits.push(0x0200_0000 + k); if hits.len() > 2 { break; } } }
        println!("lectura {} addr {:07x}: en RAM {:x?}", i, dir, hits);
        visto += 1; if visto > 40 { break; }
    }
}
