use ds_core::nds::Nds;
fn main() {
    let ruta = std::env::args().nth(1).unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(ruta).unwrap()).unwrap();
    
    for _ in 0..200 { n.cuadro(); }
    std::fs::write("/tmp/claude-0/desarm/ram.bin", &n.sis.ram).unwrap();
}
