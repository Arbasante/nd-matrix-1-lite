## Novedades de 0.2.5: arreglo del sonido que se congelaba al apagar el FX

- **Corregido:** al apagar el FX de un canal, la cola de la reverb, el delay y el gabinete se quedaba en números diminutos que el procesador calcula hasta 100 veces más lento. La carga subía al 300 %, el audio dejaba de sonar y el botón Reset no lo arreglaba. Ahora esos números se redondean a cero, como ya se hacía dentro del DAW. Medido en el programa abierto: cada bloque pasa de más de 16 ms a 1,6 ms.
- **Para Windows y Linux por igual:** este arreglo, el límite de voces, el reparto de las voces entre los núcleos, el FX que se respeta al cambiar de sonido y el botón ABOUT. Solo son de Linux la memoria fija en RAM, el buffer de JACK y la prioridad del MIDI en tiempo real.
- El límite de voces funciona en el programa; en el plugin para DAW todavía no.
- Las cifras de carga de estas notas se midieron en un equipo cuyo procesador apareció después frenado a 800 MHz por la placa. No se sabe desde cuándo, así que sirven como orientación, no como lo que rinde ese procesador.

## Novedades de 0.2.4: límite de voces cuando falta CPU

- **Ya no se quiebra ni se congela el sonido con dos pianos en capas y pedal.** Cuando un bloque de audio está por quedarse sin tiempo, el programa apaga en unos 40 ms las notas que menos se oyen: primero las ya soltadas, luego las que solo sostiene el pedal y, por último, las que tienes bajo los dedos. Cuando vuelve a sobrar CPU devuelve las voces poco a poco.
- Mientras el límite está activo, el medidor de MIDI / AUDIO muestra `voices ≤N`.
- Si el procesador alcanza, el sonido es el mismo bit a bit que antes: el límite solo actúa cuando hay sobrecarga.
- Medido con Live 7 + Jealous Upright, FX y pedal en una prueba muy densa a 128 frames: los bloques tarde bajan de 1 054–2 797 a 4 de 15 000.

## Novedades de 0.2.3

- **El FX del canal se respeta al cambiar de sonido.** Si un canal tiene el FX apagado y cargas otro piano o preset, sigue apagado. Antes, un preset lo encendía.
- **Botón ABOUT** junto a MIDI / AUDIO: versión del programa, licencia y permisos adicionales.
- **Más rápido con pianos en capas y pedal**, con el mismo sonido bit a bit: las partes de cada voz comparten el cálculo de interpolación (−14 % de carga), y el programa usa un hilo por núcleo físico (6 en un procesador de 6 núcleos; antes 4). Con Live 7 + Jealous Upright y pedal, la carga media baja del 116 % al 84 % en una prueba muy densa.

## Novedades de 0.2.2: el piano usa todos los núcleos

Mismo sonido, bit a bit (comprobado con tests que comparan cada muestra), y muchos menos cortes al tocar con pedal:

- **Las voces de cada piano se reparten entre los núcleos.** Antes, las hasta 64 voces de un piano con pedal se calculaban en un solo hilo; con muchas notas sostenidas no llegaba a tiempo y se oían cortes. Ahora se calculan en grupos en paralelo y se suman en el mismo orden de siempre.
- Medido en un i5-10500T con un piano de 64 voces y pedal, buffer de 256: la carga media baja del 99 % al 38–48 %, y en una prueba de 3 minutos con acordes densos los cortes bajan de 25 149 a 1 368.

Incluye todo lo de 0.2.1: build optimizado (LTO), memoria fija en RAM, MIDI en tiempo real y buffer de JACK elegible en MIDI / AUDIO (Linux).

## Descargas

| Archivo | Para qué |
|---|---|
| `ND-Matrix-1-Lite-…-Windows-Setup.exe` | Windows 10/11 de 64 bits: instala el programa y los plugins VST3 y CLAP para el DAW |
| `nd-matrix-1-lite_…_amd64.deb` | Debian 12 o posterior, Ubuntu 24.04 o posterior: programa y plugins |
| `nd-matrix-1-lite-…x86_64.rpm` | Fedora: programa y plugins |
| `nd-matrix-1-lite-…-linux-x86_64.tar.gz` | Otras distribuciones: los mismos archivos para copiar a mano |

Instrucciones en el `README.md` del repositorio.
