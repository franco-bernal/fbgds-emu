# fbgds

Motor de Nintendo DS escrito desde cero en Rust, sin dependencias, pensado para WebAssembly. Corre en el navegador, también en el teléfono.

## Qué emula

- Los dos procesadores: ARM9 (ARMv5TE, con CP15, ITCM y DTCM) y ARM7 (ARMv4T), con las llamadas de la BIOS resueltas en alto nivel.
- Gráficos 2D de los dos motores: fondos de texto, afines y de mapa de bits, objetos, ventanas, mezclas, captura de pantalla.
- Gráficos 3D: matrices, iluminación, texturas en todos los formatos, transparencias, sombras, niebla, sombreado por tramos y contornos.
- Sonido (16 canales), pantalla táctil, DMA, temporizadores, reloj y guardado.

## Cómo está organizado

| Archivo | Contenido |
|---|---|
| `cpu.rs` | Intérprete ARM y THUMB. Despacho por tabla: una sola decisión por instrucción, con las variantes resueltas al compilar |
| `nds.rs` | La consola: turnos de los procesadores, línea a línea |
| `jit.rs` | Generador de código: traduce a WebAssembly los tramos que el juego más repite, mientras corre |
| `sistema.rs`, `bus.rs` | Memorias, bancos de VRAM y accesos por tabla de páginas |
| `io.rs`, `cart.rs`, `backup.rs`, `rtc.rs` | Registros, DMA, cartucho, guardado y reloj |
| `video.rs` | Motores 2D |
| `gx.rs` | Geometría 3D y dibujo por software |
| `malla.rs` | Exporta la escena 3D para que la dibuje la GPU |
| `audio.rs`, `bios.rs`, `boot.rs` | Sonido, BIOS de alto nivel y arranque |
| `estado.rs` | Estados guardados: cada campo va con su nombre, así sobreviven a las versiones nuevas |
| `web.rs` | Interfaz para el navegador |

Con la GPU activa (`ds_gpu`), el motor entrega la geometría, las texturas y qué parte de la pantalla es 3D, y no dibuja ese 3D: lo hace el navegador a
la resolución de la pantalla. Si el juego captura la imagen, ese cuadro se dibuja completo por software.

El generador de código (`ds_jit`) da exactamente el mismo resultado que el intérprete, instrucción por instrucción. Arma módulos de
WebAssembly con los tramos más usados y el navegador los compila; si el juego sobrescribe su propio código, esa traducción se descarta.

## Compilar y probar

```bash
cargo test
cargo build --release --target wasm32-unknown-unknown
node tests/paralelo.mjs juego.nds     # intérprete y generador de código en paralelo, comparando todo
node tests/estados.mjs juego.nds      # guarda, carga en otra consola y comprueba que sigan iguales
```

No incluye juegos ni BIOS.

## Estado

En pruebas. Faltan la ventana de objetos y verificar más juegos.
