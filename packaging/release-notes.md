## Novedades de 0.2.1: optimización para Linux

Mismo sonido, bit a bit (comprobado con las renders de referencia), con menos carga y menos riesgo de cortes:

- **≈17 % menos CPU** en el motor: el build final se optimiza como un solo programa (LTO completo).
- **Memoria fija en RAM (Linux):** las muestras del piano no pasan a swap, así que no hay clics al volver a leerlas. Se activa sola cuando el sistema lo permite (grupo `audio`, que configura el paquete).
- **MIDI en tiempo real (Linux):** las notas del teclado llegan sin esperar detrás del escritorio cuando la CPU está ocupada.
- **Buffer de JACK elegible (Linux):** en MIDI / AUDIO, con el driver JACK, eliges la latencia (64 a 4096 frames; por defecto 256 = 5,3 ms). El programa se lo pide a PipeWire; ya no hace falta tocar su configuración.

Recomendado en Linux: driver **JACK** (PipeWire con `pipewire-jack`). Límite conocido: un piano con mucho pedal (64 voces sonando a la vez) puede pedir más CPU de la que hay y cortar con cualquier buffer; se está trabajando en repartir sus voces entre núcleos.

## Descargas

| Archivo | Para qué |
|---|---|
| `ND-Matrix-1-Lite-…-Windows-Setup.exe` | Windows 10/11 de 64 bits: instala el programa y los plugins VST3 y CLAP para el DAW |
| `nd-matrix-1-lite_…_amd64.deb` | Debian 12 o posterior, Ubuntu 24.04 o posterior: programa y plugins |
| `nd-matrix-1-lite-…x86_64.rpm` | Fedora: programa y plugins |
| `nd-matrix-1-lite-…-linux-x86_64.tar.gz` | Otras distribuciones: los mismos archivos para copiar a mano |

Instrucciones en el `README.md` del repositorio.
