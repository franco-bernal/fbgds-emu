// Compara dos motores cuadro a cuadro con las mismas teclas: uno interpreta y el otro usa el generador de código (src/jit.rs).
// Se comparan procesadores, memorias, imagen y sonido; a la primera diferencia termina con error. Los módulos generados se
// entregan con atraso, como en el navegador, donde se compilan mientras el juego sigue corriendo.
//
//   cargo build --release --target wasm32-unknown-unknown
//   node tests/paralelo.mjs juego.nds [cuadros=2000] [atraso=4]        (también con bun, que usa el motor de Safari)
import fs from "node:fs";

const [rom, cuadros = "2000", atraso = "4"] = process.argv.slice(2);
if (!rom) throw new Error("Falta la ruta del juego (.nds)");
const datos = fs.readFileSync(rom);
const wasm = fs.readFileSync(new URL("../target/wasm32-unknown-unknown/release/ds_core.wasm", import.meta.url));

async function abrir() {
	const n = (await WebAssembly.instantiate(wasm, {})).instance.exports;
	const p = n.ds_reservar(datos.length);
	new Uint8Array(n.memory.buffer, p, datos.length).set(datos);
	if (!n.ds_iniciar()) throw new Error("El motor no pudo abrir el juego");
	n.ds_gpu(1);
	return n;
}
const sonido = (n) => new Int16Array(n.memory.buffer, n.ds_audio_ptr(), n.ds_audio_n());

const a = await abrir();
const b = await abrir();
const tabla = b.__indirect_function_table;
b.ds_jit(1, tabla.length);
let enCamino = null;
let modulos = 0;
const ms = [0, 0];

for (let f = 0; f < +cuadros; f++) {
	// Start y A de vez en cuando, para avanzar por los menús
	const teclas = f > 300 && f % 60 < 30 ? (f % 120 < 60 ? 1 : 8) : 0;
	[a, b].forEach((n, i) => {
		n.ds_teclas(teclas);
		const t = performance.now();
		n.ds_cuadro();
		ms[i] += performance.now() - t;
	});
	const mal = ["ARM9", "ARM7", "RAM", "VRAM", "WRAM", "imagen"].filter((_, i) => a.ds_huella(i) !== b.ds_huella(i));
	const [sa, sb] = [sonido(a), sonido(b)];
	if (sa.length !== sb.length || sa.some((v, i) => v !== sb[i])) mal.push("sonido");
	if (mal.length) {
		console.error(`Diferencia en el cuadro ${f}: ${mal.join(", ")}`);
		process.exit(1);
	}
	for (const n of [a, b]) {
		n.ds_audio_vaciar();
		n.ds_gpu_texturas_listas();
	}
	if (enCamino && f >= enCamino.llega) {
		await WebAssembly.instantiate(enCamino.bytes, { e: b });
		b.ds_jit_listo(enCamino.serie);
		enCamino = null;
	}
	const hasta = b.ds_jit_tabla();
	if (hasta) {
		if (enCamino) throw new Error("El motor pidió otro módulo sin esperar el anterior");
		if (tabla.length < hasta) tabla.grow(Math.max(8192, hasta - tabla.length));
		const largo = b.ds_jit_armar();
		enCamino = { serie: b.ds_jit_serie(), llega: f + (modulos++ % (+atraso + 1)), bytes: new Uint8Array(b.memory.buffer, b.ds_jit_modulo(), largo).slice() };
	}
}
console.log(`Iguales en ${cuadros} cuadros. Trazas en uso: ${b.ds_jit_hechas()}. Interpretado ${(ms[0] / cuadros).toFixed(2)} ms, generado ${(ms[1] / cuadros).toFixed(2)} ms por cuadro.`);
