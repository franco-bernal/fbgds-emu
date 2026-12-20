use ds_core::nds::Nds;
use ds_core::Bus;
use ds_core::sistema::{Bus9, Bus7};
fn main() {
    let ruta = std::env::args().nth(1).unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(ruta).unwrap()).unwrap();
    for _ in 0..40 { n.cuadro(); }
    println!("ipc_sync={:x?}", n.sis.ipc_sync);
    let pc9 = n.c9.r[15].wrapping_sub(8);
    let pc7 = n.c7.r[15].wrapping_sub(8);
    println!("ARM9 thumb={} regs={:08x?}", n.c9.cpsr & 0x20 != 0, n.c9.r);
    let mut b = Bus9(&mut n.sis);
    for i in 0..12u32 { println!("9 {:08x}: {:08x}", pc9 - 16 + i * 4, b.leer32(pc9 - 16 + i * 4)); }
    println!("ARM7 thumb={} regs={:08x?}", n.c7.cpsr & 0x20 != 0, n.c7.r);
    let mut b = Bus7(&mut n.sis);
    for i in 0..12u32 { println!("7 {:08x}: {:08x}", pc7 - 16 + i * 4, b.leer32(pc7 - 16 + i * 4)); }
}
