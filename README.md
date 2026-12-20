# ds-core

Motor propio de Nintendo DS (Rust, sin dependencias, pensado para WebAssembly).

## Estado

Etapa 1: los dos procesadores. `Cpu` es un ARM con ARMv4T (ARM7) y ARMv5TE (ARM9: CLZ, BLX, QADD/QSUB, SMULxy y familia, LDRD/STRD, CP15, cambio ARM/THUMB al cargar el PC). La memoria se conecta con el trait `Bus`. 7 pruebas con instrucciones escritas a mano (`cargo test`).

Sigue: mapa de memoria, arranque directo desde la cabecera de la ROM, DMA y temporizadores, gráficos 2D, pantalla táctil, sonido y por último el 3D.
