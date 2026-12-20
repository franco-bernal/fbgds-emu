use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    if let Some(p) = a.get(2) { n.depurar = true; n.parar_en = Some(u32::from_str_radix(p, 16).unwrap()); }
    for _ in 0..400 { n.cuadro(); if n.parada { break; } }
    println!("cuadros={}", n.cuadros);
    std::fs::write("/tmp/ds-ram.bin", &n.sis.ram).unwrap();
    std::fs::write("/tmp/ds-dtcm.bin", &n.sis.dtcm).unwrap();
}
