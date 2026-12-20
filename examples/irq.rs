use ds_core::nds::Nds;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    for _ in 0..200 { n.cuadro(); }
    let s = &n.sis;
    println!("dispstat={:04x?} ime={:?} ie={:x?} if={:x?}", s.dispstat, s.ime, s.ie, s.iff);
    for p in 0..2 { for t in 0..4 { let x = s.timers[p][t]; println!("timer{}[{}] cnt={:04x} rel={:04x} ctl={:04x}", p, t, x.contador, x.recarga, x.control); } }
    println!("fifo_cnt={:x?} q9={} q7={}", s.fifo_cnt, s.fifo[0].len(), s.fifo[1].len());
}
