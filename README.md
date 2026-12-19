# ND Matrix 1 Lite

Programa para tocar en vivo: ocho canales en ocho bancos (pianos, samples, programs y un
synth), la columna del órgano, los efectos y las pestañas PIANO, ORGAN y SYNTH para editar cada
sonido. Lee los bancos y sonidos de la Nord Stage 4 (`.ns4b`, `.ns4p`, `.ns4y`, `.npno`,
`.nsmp4`, ...) sin modificarlos nunca.

Es la versión Lite de **ND Matrix 1** (ymatrix1); el resto del proyecto original se quitó.
"Nord", "Clavia" y "Nord Stage" son nombres de sus dueños y aparecen solo para decir con qué archivos
funciona; el programa no tiene relación con Nord Keyboards / Clavia DMI AB.

## Licencia

El código sigue bajo la [PolyForm Noncommercial License 1.0.0](LICENSE), con el permiso adicional
de [ADDITIONAL-PERMISSIONS.md](ADDITIONAL-PERMISSIONS.md) (hacer, tocar y grabar música, también
en presentaciones pagadas). No se puede vender ni distribuir por dinero. Licencias de las
dependencias: [licenses/](licenses/). Uso del nombre: [TRADEMARKS.md](TRADEMARKS.md).

Required Notice: Copyright (c) 2026 ymatrix1 (https://github.com/ymatrix1/nord-stage-4-emulator)

## Instalar

Los archivos están en **Releases** de este repositorio.

**Windows:** abre `ND-Matrix-1-Lite-…-Windows-Setup.exe`. Instala el programa y los plugins VST3 y
CLAP en las carpetas donde los buscan los DAW. El instalador no está firmado: si Windows avisa, elige
"Más información" → "Ejecutar de todas formas".

**Debian 12 o posterior, Ubuntu 24.04 o posterior** (en la carpeta de la descarga):

```bash
sudo apt install ./nd-matrix-1-lite_*_amd64.deb
```

**Fedora:**

```bash
sudo dnf install ./nd-matrix-1-lite-*.x86_64.rpm
```

En Linux, una sola vez, para que el sonido tenga prioridad (después cierra sesión y vuelve a entrar):

```bash
sudo usermod -aG audio "$USER"
```

En **MIDI / AUDIO** elige el driver **JACK / PipeWire** para la menor latencia. El tamaño del buffer
lo pone PipeWire; por ejemplo, 64 muestras: `pw-metadata -n settings 0 clock.force-quantum 64`.

## Descargar desde la terminal

El repositorio es privado: la descarga pide tu cuenta de GitHub. Con [GitHub CLI](https://cli.github.com)
(una vez: `gh auth login`):

**Windows (PowerShell):**

```powershell
gh release download v0.2.5 -R Arbasante/nd-matrix-1-lite -p "*Windows-Setup.exe" -D $env:TEMP --clobber
Start-Process (Get-ChildItem "$env:TEMP\ND-Matrix-1-Lite-*-Windows-Setup.exe").FullName -Wait
```

**Debian / Ubuntu:**

```bash
gh release download v0.2.5 -R Arbasante/nd-matrix-1-lite -p '*.deb' -D /tmp --clobber
sudo apt install /tmp/nd-matrix-1-lite_*_amd64.deb
```

**Fedora:**

```bash
gh release download v0.2.5 -R Arbasante/nd-matrix-1-lite -p '*.rpm' -D /tmp --clobber
sudo dnf install /tmp/nd-matrix-1-lite-*.x86_64.rpm
```

**Otra distribución** (sin instalar, todo en una carpeta):

```bash
gh release download v0.2.5 -R Arbasante/nd-matrix-1-lite -p '*linux-x86_64.tar.gz' -D /tmp --clobber
tar -xzf /tmp/nd-matrix-1-lite-*-linux-x86_64.tar.gz -C ~
```

## Usar sin DAW (standalone)

Desde el menú de inicio (Windows) o el menú de aplicaciones (Linux): **ND Matrix 1 Lite**. Desde la
terminal:

| | Windows (PowerShell) | Linux |
|---|---|---|
| Abrir | `& "$env:ProgramFiles\ND Matrix 1 Lite\nd-matrix-1-lite.exe"` | `nd-matrix-1-lite` |
| Abrir con una carpeta o banco de sonidos | `& "$env:ProgramFiles\ND Matrix 1 Lite\nd-matrix-1-lite.exe" "D:\Sonidos"` | `nd-matrix-1-lite ~/Sonidos` |
| Abrir con la ventana MIDI / AUDIO | `... nd-matrix-1-lite.exe --setup` | `nd-matrix-1-lite --setup` |
| Ver las salidas de audio | `... nd-matrix-1-lite.exe --audio-check ""` | `nd-matrix-1-lite --audio-check ""` |

Con el `.tar.gz`, en Linux: `~/nd-matrix-1-lite-0.2.5-linux-x86_64/nd-matrix-1-lite`.

Al abrirlo por primera vez: **MIDI / AUDIO** → elige tu teclado MIDI y la salida de audio (en Windows,
**WASAPI exclusive** da la menor latencia; en Linux, **JACK / PipeWire**). Después **OPEN SOUNDS** →
la carpeta o el banco con tus sonidos.

## En un DAW

Busca **ND Matrix 1 Lite** entre los instrumentos (VST3 o CLAP; si no sale, vuelve a escanear los
plugins). Es la misma ventana: el audio y el teclado los pone el DAW. La primera vez trae las carpetas
de sonidos del programa, con los canales vacíos. El proyecto del DAW guarda canales, sonidos y
efectos; los ocho bancos de SAVE son los mismos que los del programa. Al exportar, espera a que los
sonidos terminen de cargar. Se puede cambiar el tamaño desde la esquina de abajo a la derecha.

## Compilar y abrir

```powershell
cargo build --release -p nord-lite -p nord-lite-plugin
.\target\release\nd-matrix-1-lite.exe
```

GitHub compila todo en cada cambio (`.github/workflows/build.yml`). Para publicar una versión: sube
`version` en `Cargo.toml` y crea el tag `vX.Y.Z`.

Ajustes: `%APPDATA%\ns4\lite.json` (Linux: `~/.config/ns4/lite.json`); bancos guardados con SAVE:
`lite_banks.json`, en la misma carpeta.

## Tus propios sonidos (un VST sampleado en REAPER)

1. En REAPER: Actions → Show action list → New action → Load ReaScript... y elige
   `herramientas\ND Lite - Samplear VST.lua` (solo la primera vez).
2. Pon tu VST con su EQ y efectos, selecciona su pista (o sus pistas) y ejecuta la acción.
3. Elige nombre, notas, fuerzas de golpe y duración. El script graba cada nota en WAV de 24 bits
   y 48 kHz, en estéreo, y escribe un `.sfz` en `Documentos\Sonidos ND\<nombre>`.
4. En el programa: abre la lista de un canal → **Load SFZ...** → el archivo `.sfz`.

Antes de grabar, el script hace una prueba con la nota más baja, la del medio y la más alta a la
fuerza más alta. Si tu sonido llega a 0 dB, baja el volumen de la pista mientras graba (lo justo
para quedar en -3 dB) y luego lo deja como estaba. La prueba también mide el estéreo de tu sonido.

Cada nota se graba por separado y después se revisa el archivo. Si salió en silencio, saturada o
perdió el estéreo de tu sonido (el VST cambió mientras grababa: preset sin cargar o efectos
apagados), se graba otra vez. Si sigue mal, no entra en el SFZ y el script te dice cuáles fueron.
Carga tu sonido en el VST y tócalo antes de ejecutar el script. Entre nota y nota el script no
recarga el VST (algunos, como Rhodes Affair 2, cierran REAPER al hacerlo): le manda por MIDI
"silencio total" y pedal arriba. Si REAPER se cierra a mitad, ábrelo, carga el VST y usa
**reparar**: sigue donde quedó. Si vuelves a usar el mismo nombre, el script ofrece **reparar**:
graba solo las notas que faltan o salieron mal.

El phaser y la reverb se pueden grabar o apagar al grabar (opción "Apagar efectos con") y usar los
del programa, que sí se mueven en vivo. Una nota sostenida más tiempo que la duración grabada se
apaga: para pads y cuerdas, sube la duración.

Cómo suena en el programa:

- **Fuerza de golpe:** cada capa suena con el volumen con que se grabó. Una nota suave del VST
  suena suave, sin bajarla otra vez.
- **Al soltar la tecla:** suena la cola grabada del VST (el SFZ trae una región `trigger=release`
  por nota), empezando con el volumen que tenía la nota. Los SFZ grabados antes de este cambio no
  la traen: vuelve a usar el script con el mismo nombre y elige **reparar**, y el SFZ se escribe de
  nuevo con las colas.
- **Pedal:** un sonido grabado no recibe la resonancia de cuerdas ni el ruido de pedal del piano:
  trae su propio sonido.
- **Memoria:** el silencio del final de cada grabación no se carga, y si el VST suena igual en los
  dos lados, se guarda uno solo.

## Qué quedó en la carpeta

| Carpeta | Qué es |
|---|---|
| `crates/nord-lite` | El programa (ventana, canales, bancos, pestañas) |
| `crates/nord-lite-plugin` | El plugin VST3 y CLAP |
| `crates/nord-core` | El motor de sonido y la lectura de archivos |
| `crates/nord-gui`, `crates/nord-panel` | Audio, MIDI y el dibujo del panel |
| `crates/nord-sharc` | Parte del motor de efectos |
| `packaging/` | El instalador de Windows y los paquetes de Debian y Fedora |
| `vendor/nih_plug_egui` | La ventana dentro del DAW, con arreglos propios |
| `herramientas/` | El script de REAPER que samplea un VST |
| `docs/research/data`, `docs/research/sharc-*` | Tablas que el motor lee al compilar |
| `docs/DECISIONS.md` y demás | No están: el respaldo `nd-matrix-1-respaldo-2026-12-12.zip` tiene todo lo anterior |
