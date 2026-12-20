use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    for _ in 0..200 { n.cuadro(); }
    for c in 0..4 { let d = n.sis.dma[0][c]; println!("DMA9[{}] src={:08x} dst={:08x} cnt={:x} ctl={:04x} int:{:x}/{:x}/{:x}", c, d.origen, d.destino, d.cuenta, d.control, d.origen_int, d.destino_int, d.cuenta_int); }
    println!("io9 dc/de = {:02x?}", &n.sis.io9[0xd4..0xe0]);
}
