use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let total: u32 = a[2].parse().unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    for f in 0..total {
        // pulsa A cada 120 cuadros
        let k = f.saturating_sub(1200);
        n.teclas(if f >= 1200 && k % 120 < 8 { 1 } else { 0 });
        n.cuadro();
        if f % 400 == 399 {
            let g = &n.sis.gx;
            let mut v: Vec<(usize, u32)> = g.cuentas.iter().enumerate().filter(|x| *x.1 > 0).map(|(i, c)| (i, *c)).collect();
            v.sort_by_key(|x| std::cmp::Reverse(x.1));
            println!("  ie9={:x} ime9={} if9={:x} pc9={:08x} det9={} gxstat_raw={:02x}{:02x}{:02x}{:02x} powcnt={:x}", n.sis.ie[0], n.sis.ime[0], n.sis.iff[0], n.c9.r[15], n.c9.detenido, n.sis.io9[0x603], n.sis.io9[0x602], n.sis.io9[0x601], n.sis.io9[0x600], n.sis.powcnt1);
            println!("f{} swaps={} polys={} cull={} clip={} dispcnt={:08x} cmds={:x?}", f + 1, g.swaps, g.polys_total, g.polys_cull, g.polys_clip, u32::from_le_bytes([n.sis.io9[0], n.sis.io9[1], n.sis.io9[2], n.sis.io9[3]]), &v[..v.len().min(12)]);
        }
    }
}
