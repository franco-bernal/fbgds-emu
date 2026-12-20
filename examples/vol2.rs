use ds_core::nds::Nds;
use ds_core::Bus;
use ds_core::sistema::Bus9;
fn main() {
    let ruta = std::env::args().nth(1).unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(ruta).unwrap()).unwrap();
    for _ in 0..31 { n.cuadro(); }
    let mut b = Bus9(&mut n.sis);
    for i in 0..24u32 { println!("{:08x}: {:08x}", 0x0200c9b0 + i * 4, b.leer32(0x0214d8a0 + i * 4)); }
}
