use ds_core::nds::Nds;
fn main() {
    let ruta = std::env::args().nth(1).unwrap();
    let cuadros: u32 = std::env::args().nth(2).map(|s| s.parse().unwrap()).unwrap_or(60);
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(ruta).unwrap()).unwrap();
    for f in 0..cuadros {
        n.cuadro();
        if f % 10 == 0 || f + 1 == cuadros {
            let s = &n.sis;
            println!("f{} pc9={:08x} pc7={:08x} cpsr9={:x} cpsr7={:x} det9={} det7={} dispA={:08x} pow={:x} ime9={} ie9={:x} if9={:x} ime7={} ie7={:x} if7={:x} wram={}",
                f, n.c9.r[15].wrapping_sub(8), n.c7.r[15].wrapping_sub(8), n.c9.cpsr, n.c7.cpsr, n.c9.detenido, n.c7.detenido,
                u32::from_le_bytes([s.io9[0], s.io9[1], s.io9[2], s.io9[3]]), s.powcnt1, s.ime[0], s.ie[0], s.iff[0], s.ime[1], s.ie[1], s.iff[1], s.wramcnt);
        }
    }
}
