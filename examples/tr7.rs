use ds_core::nds::Nds;
use ds_core::Bus;
use ds_core::sistema::Bus7;
fn main() {
    let ruta = std::env::args().nth(1).unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(ruta).unwrap()).unwrap();
    for _ in 0..40 { n.cuadro(); }
    let mut last = 0u32;
    for i in 0..400000 {
        let pc = n.c7.r[15].wrapping_sub(if n.c7.cpsr & 0x20 != 0 {4} else {8});
        let op = Bus7(&mut n.sis).leer32(pc);
        if i < 300 || pc.abs_diff(last) > 64 { if i < 3000 { println!("{:08x}: {:08x} r0={:x} r1={:x} r4={:x} r5={:x}", pc, op, n.c7.r[0], n.c7.r[1], n.c7.r[4], n.c7.r[5]); } }
        last = pc;
        n.c7.ejecutar(&mut Bus7(&mut n.sis));
    }
}
