use ds_core::nds::Nds;
use ds_core::Bus;
use ds_core::sistema::Bus7;
fn main() {
    let ruta = std::env::args().nth(1).unwrap();
    let ini = u32::from_str_radix(&std::env::args().nth(2).unwrap(), 16).unwrap();
    let cnt: u32 = std::env::args().nth(3).unwrap().parse().unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(ruta).unwrap()).unwrap();
    for _ in 0..40 { n.cuadro(); }
    let mut b = Bus7(&mut n.sis);
    for i in 0..cnt { println!("{:08x}: {:08x}", ini + i * 4, b.leer32(ini + i * 4)); }
}
