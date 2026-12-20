use ds_core::nds::Nds;
fn main() {
    let ruta = std::env::args().nth(1).unwrap();
    let obj = u32::from_str_radix(&std::env::args().nth(2).unwrap(), 16).unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(ruta).unwrap()).unwrap();
    n.depurar = true;
    for _ in 0..400 { n.cuadro(); if n.parada { break; } }
    let b = obj.to_le_bytes();
    for i in (0..n.sis.ram.len() - 4).step_by(4) { if n.sis.ram[i..i+4] == b { println!("valor {:x} en {:08x}", obj, 0x0200_0000 + i); } }
}
