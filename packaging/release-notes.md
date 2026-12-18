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
