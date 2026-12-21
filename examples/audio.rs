use ds_core::nds::Nds;
// uso: audio ROM salida.wav cuadros
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut n = Nds::nuevo();
    n.cargar(std::fs::read(&a[1]).unwrap()).unwrap();
    let total: u32 = a[3].parse().unwrap();
    let mut pcm: Vec<i16> = Vec::new();
    for f in 0..total {
        n.teclas(if (f / 10) % 2 == 0 && f > 600 { 1 } else { 0 });
        n.cuadro();
        pcm.extend_from_slice(&n.sis.audio.salida);
        n.sis.audio.salida.clear();
    }
    let rms = (pcm.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / pcm.len().max(1) as f64).sqrt();
    let pico = pcm.iter().map(|&v| (v as i32).abs()).max().unwrap_or(0);
    println!("muestras (i16): {}  segundos: {:.1}  rms: {:.0}  pico: {}", pcm.len(), pcm.len() as f64 / 2.0 / 32768.0, rms, pico);
    let mut w = Vec::new();
    let bytes = (pcm.len() * 2) as u32;
    w.extend_from_slice(b"RIFF"); w.extend_from_slice(&(36 + bytes).to_le_bytes()); w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes()); w.extend_from_slice(&1u16.to_le_bytes()); w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&32768u32.to_le_bytes()); w.extend_from_slice(&(32768u32 * 4).to_le_bytes()); w.extend_from_slice(&4u16.to_le_bytes()); w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data"); w.extend_from_slice(&bytes.to_le_bytes());
    for v in &pcm { w.extend_from_slice(&v.to_le_bytes()); }
    std::fs::write(&a[2], w).unwrap();
}
