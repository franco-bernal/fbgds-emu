use ds_core::nds::Nds;
use ds_core::sistema::Bus9;
use ds_core::Bus;
use std::collections::HashMap;
fn main() {
    let ruta = std::env::args().nth(1).unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(ruta).unwrap()).unwrap();
    for _ in 0..100 { n.cuadro(); }
    let mut h: HashMap<u32, u32> = HashMap::new();
    for _ in 0..200000 {
        let pc = n.c9.r[15].wrapping_sub(if n.c9.cpsr & 0x20 != 0 { 4 } else { 8 });
        *h.entry(pc).or_insert(0) += 1;
        n.c9.ejecutar(&mut Bus9(&mut n.sis));
    }
    let mut v: Vec<_> = h.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    let thumb = n.c9.cpsr & 0x20 != 0;
    println!("thumb={} cpsr={:x} det={}", thumb, n.c9.cpsr, n.c9.detenido);
    for (pc, c) in v.iter().take(14) {
        let op = if thumb { Bus9(&mut n.sis).leer16(*pc) as u32 } else { Bus9(&mut n.sis).leer32(*pc) };
        println!("{:08x} x{} op={:x}", pc, c, op);
    }
    println!("regs={:x?}", n.c9.r);
}
