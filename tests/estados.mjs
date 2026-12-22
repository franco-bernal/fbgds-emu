// Prueba los estados guardados: se toma una foto a mitad del juego, se carga en otra consola que iba por otro lado y las dos siguen
// con las mismas teclas. A partir de ahí tienen que ser idénticas cuadro a cuadro.
//
//   node tests/estados.mjs juego.nds [cuadro de la foto=1200] [cuadros después=400]
import fs from "node:fs";
import zlib from "node:zlib";

const [rom, en = "1200", despues = "400"] = process.argv.slice(2);
const datos = fs.readFileSync(rom);
const wasm = fs.readFileSync(new URL("../target/wasm32-unknown-unknown/release/ds_core.wasm", import.meta.url));
const copiar = (n, d) => {
	const p = n.ds_reservar(d.length); // puede agrandar la memoria: se mira después
	new Uint8Array(n.memory.buffer, p, d.length).set(d);
};

async function abrir() {
	const n = (await WebAssembly.instantiate(wasm, {})).instance.exports;
	copiar(n, datos);
	if (!n.ds_iniciar()) throw new Error("El motor no pudo abrir el juego");
	n.ds_gpu(1);
	return n;
}
const teclas = (f) => (f > 300 && f % 60 < 30 ? (f % 120 < 60 ? 1 : 8) : 0);
const correr = (n, f) => {
	n.ds_teclas(teclas(f));
	n.ds_cuadro();
};
const NOMBRES = ["ARM9", "ARM7", "RAM", "VRAM", "WRAM", "imagen"];

const a = await abrir();
const b = await abrir();
for (let f = 0; f < +en; f++) correr(a, f);
for (let f = 0; f < +en / 3; f++) correr(b, f); // la otra va por un punto distinto

let t = performance.now();
const largo = a.ds_foto_tomar();
const foto = new Uint8Array(a.memory.buffer, a.ds_foto_ptr(), largo).slice();
const tomar = performance.now() - t;
a.ds_foto_soltar();

// un estado dañado o ajeno no debe tocar el juego en curso
const antes = NOMBRES.map((_, i) => b.ds_huella(i)).join();
const rota = foto.slice();
rota[rota.length >> 1] ^= 1;
for (const mala of [rota, foto.slice(0, 100), new Uint8Array(50)]) {
	copiar(b, mala);
	if (b.ds_foto_cargar() !== 0) throw new Error("Aceptó un estado dañado");
}
if (NOMBRES.map((_, i) => b.ds_huella(i)).join() !== antes) throw new Error("Un estado dañado cambió el juego");

t = performance.now();
copiar(b, foto);
if (!b.ds_foto_cargar()) throw new Error("No cargó el estado");
const cargar = performance.now() - t;

let imagen = 0;
for (const n of [a, b]) n.ds_audio_vaciar();
for (let f = +en; f < +en + +despues; f++) {
	correr(a, f);
	correr(b, f);
	const mal = NOMBRES.filter((_, i) => a.ds_huella(i) !== b.ds_huella(i));
	const [sa, sb] = [a, b].map((n) => new Int16Array(n.memory.buffer, n.ds_audio_ptr(), n.ds_audio_n()));
	if (sa.length !== sb.length || sa.some((v, i) => v !== sb[i])) mal.push("sonido");
	// la imagen puede tardar un cuadro en rearmarse
	if (mal.length === 1 && mal[0] === "imagen" && f < +en + 3) imagen++;
	else if (mal.length) {
		console.error(`Diferencia ${f - +en} cuadros después de cargar: ${mal.join(", ")}`);
		process.exit(1);
	}
	for (const n of [a, b]) {
		n.ds_audio_vaciar();
		n.ds_gpu_texturas_listas();
	}
}
console.log(
	`Iguales en ${despues} cuadros después de cargar (imagen rearmada en ${imagen}). Estado: ${(largo / 1048576).toFixed(1)} MB, ` +
		`${(zlib.gzipSync(foto).length / 1048576).toFixed(2)} MB comprimido. Tomarlo ${tomar.toFixed(0)} ms, cargarlo ${cargar.toFixed(0)} ms.`,
);
