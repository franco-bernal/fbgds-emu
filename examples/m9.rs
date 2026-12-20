use ds_core::nds::Nds;
use ds_core::sistema::Bus9;
use ds_core::Bus;
fn main() {
    let ruta = std::env::args().nth(1).unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(ruta).unwrap()).unwrap();
    for _ in 0..100 { n.cuadro(); }
    let mut b = Bus9(&mut n.sis);
    let lit = b.leer32(0x2151610);
    println!("literal={:08x} valor16={:04x} valor32={:08x}", lit, b.leer16(lit), b.leer32(lit));
    for i in 0..40u32 { println!("{:08x}: {:04x}", 0x21514f6 + i*2, b.leer16(0x21514f6 + i*2)); }
    println!("RTC en 27fffe8: {:02x?}", (0..8).map(|i| b.leer8(0x27fffe8 + i)).collect::<Vec<_>>());
}
