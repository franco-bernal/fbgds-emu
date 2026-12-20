use ds_core::nds::Nds;
use ds_core::sistema::Bus9;
use ds_core::Bus;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    n.depurar = true;
    n.parar_en = Some(u32::from_str_radix(&a[2], 16).unwrap());
    for _ in 0..400 { n.cuadro(); if n.parada { break; } }
    let r = n.anillo9.back().unwrap().1;
    println!("regs={:x?}", r);
    let mut b = Bus9(&mut n.sis);
    for k in [5usize, 4, 6] { let p = r[k]; println!("r{}={:x}: {:08x} {:08x} {:08x} {:08x}", k, p, b.leer32(p), b.leer32(p+4), b.leer32(p+8), b.leer32(p+12)); }
    let o = b.leer32(r[5]); println!("[r5]={:x}: {:08x} {:08x} {:08x} {:08x}", o, b.leer32(o), b.leer32(o+4), b.leer32(o+8), b.leer32(o+12));
}
