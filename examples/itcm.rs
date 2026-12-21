use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let total: u32 = a[2].parse().unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    n.depurar = std::env::var("DEPURAR").is_ok();
    for f in 0..total {
        let k = f.saturating_sub(1200);
        n.teclas(if f >= 1200 && k % 120 < 8 { 1 } else { 0 });
        n.cuadro();
    }
    std::fs::write("/tmp/ds-itcm.bin", &n.sis.itcm).unwrap();
    std::fs::write("/tmp/ds-ram.bin", &n.sis.ram).unwrap();
    println!("pc9={:08x} r={:x?}", n.c9.r[15], n.c9.r);
}
