use ds_core::nds::Nds;
use std::time::Instant;
// bench ROM cuadros [desde]: mide la velocidad por partes
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let total: u32 = a[2].parse().unwrap();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    let t = Instant::now();
    let mut ult = Instant::now();
    for f in 0..total {
        let k = f.saturating_sub(1200);
        n.teclas(if f >= 1200 && k % 120 < 8 { 1 } else { 0 });
        n.cuadro();
        if f % 200 == 199 {
            let dt = ult.elapsed().as_secs_f64();
            ult = Instant::now();
            let p = n.sis.perf;
            println!("f{:5}: {:5.1} fps  | cpu {:4.0} ms  2D {:4.0} ms  3D {:4.0} ms (acum) polys={} swaps={}", f + 1, 200.0 / dt, p[0] as f64 / 1e6, p[1] as f64 / 1e6, p[2] as f64 / 1e6, n.sis.gx.polys_total, n.sis.gx.swaps);
        }
    }
    println!("total {:.1}s", t.elapsed().as_secs_f64());
}
