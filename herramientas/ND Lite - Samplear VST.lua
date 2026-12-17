-- ND Lite - Samplear VST (script para REAPER)
--
-- Graba nota por nota el sonido de las pistas seleccionadas (el VST con su EQ y sus efectos) y
-- escribe un instrumento SFZ listo para cargar en ND Matrix 1 Lite con el boton "Load SFZ...".
--
-- Uso:
--   1. En REAPER, Actions > Show action list > New action > Load ReaScript... y elige este archivo.
--   2. Pon tu VST (uno o varios, en una o varias pistas) y selecciona esas pistas.
--   3. Ejecuta la accion "ND Lite - Samplear VST.lua", revisa las opciones y pulsa OK.
--   4. Al terminar te dice la carpeta. En ND Matrix 1 Lite: canal > Load SFZ... > el archivo .sfz.
--
-- Cada nota se graba por separado. Antes de cada una se reinicia el VST (se apaga y se vuelve a
-- cargar con sus mismos ajustes), y despues se revisa el archivo: si salio en silencio o con un
-- golpe saturado se graba otra vez. Las que siguen mal no entran en el SFZ.
--
-- Si eliges una carpeta que ya existe, el script ofrece REPARAR: solo graba de nuevo las notas
-- que faltan o salieron mal, y deja las buenas.
--
-- El script deja el proyecto como estaba: borra las notas que puso, devuelve el solo, los efectos
-- que apago y los ajustes de render.

local TITLE = "ND Lite - Samplear VST"
local STATE = "ND Lite Samplear VST"

-- Una grabacion "en silencio" no pasa de -80 dB en ningun momento; una "saturada" llega a 0 dB
-- (el golpe de un efecto que se descontrola, como el que dejo muda una grabacion anterior).
local SILENT = 10 ^ (-80 / 20)
local FULL = 0.999

local function msg(text)
  reaper.ShowMessageBox(text, TITLE, 0)
end

local function trim(s)
  return (s:gsub("^%s+", ""):gsub("%s+$", ""))
end

local function split(s, sep)
  local out = {}
  for part in (s .. sep):gmatch("(.-)" .. sep:gsub("%p", "%%%0")) do
    out[#out + 1] = trim(part)
  end
  return out
end

-- Nombre seguro para un archivo de Windows.
local function safe(name)
  name = trim(name:gsub('[\\/:%*%?"<>|]', " "):gsub("%s+", " "))
  if name == "" then name = "Sonido" end
  return name
end

local NOTE_NAMES = { "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B" }
local function note_name(n)
  return NOTE_NAMES[n % 12 + 1] .. tostring(n // 12 - 1)
end

---------------------------------------------------------------------------------------------------
-- 1. Pistas a grabar: las seleccionadas, o la primera con un instrumento.
---------------------------------------------------------------------------------------------------
local tracks = {}
for i = 0, reaper.CountSelectedTracks(0) - 1 do
  tracks[#tracks + 1] = reaper.GetSelectedTrack(0, i)
end
if #tracks == 0 then
  for i = 0, reaper.CountTracks(0) - 1 do
    local tr = reaper.GetTrack(0, i)
    if reaper.TrackFX_GetInstrument(tr) >= 0 then
      tracks[1] = tr
      break
    end
  end
end
if #tracks == 0 then
  msg("Selecciona la pista (o las pistas) con tu VST y vuelve a ejecutar el script.")
  return
end
local master = reaper.GetMasterTrack(0)

---------------------------------------------------------------------------------------------------
-- 2. Opciones (las de la ultima vez quedan puestas).
---------------------------------------------------------------------------------------------------
local docs = (os.getenv("USERPROFILE") or "C:") .. "\\Documents\\Sonidos ND"
local labels = table.concat({
  "Nombre del sonido",
  "Nota mas baja (36 = C2)",
  "Nota mas alta (96 = C7)",
  "Cada cuantos semitonos",
  "Fuerzas de golpe (1-127)",
  "Duracion de la nota (seg)",
  "Cola despues de soltar (seg)",
  "Apagar efectos con (ej: phaser,reverb)",
  "Carpeta donde guardar",
}, ",") .. ",separator=|,extrawidth=260"
local defaults = reaper.GetExtState(STATE, "options")
-- Las opciones de antes tenian una mas ("Reiniciar el VST"): se quita, el resto se conserva.
if select(2, defaults:gsub("|", "")) == 9 then
  local old = split(defaults, "|")
  table.remove(old, 9)
  defaults = table.concat(old, "|")
end
if select(2, defaults:gsub("|", "")) ~= 8 then
  defaults = table.concat({ "Mi Sonido", "36", "96", "2", "20,45,70,95,127", "8", "5", "", docs }, "|")
end

local ok, answer = reaper.GetUserInputs(TITLE, 9, labels, defaults)
if not ok then return end
reaper.SetExtState(STATE, "options", answer, true)
local f = split(answer, "|")
local name = safe(f[1])
local low, high, step = tonumber(f[2]), tonumber(f[3]), tonumber(f[4])
local hold, tail = tonumber(f[6]), tonumber(f[7])
local off_words = {}
for _, w in ipairs(split(f[8]:lower(), ",")) do
  if w ~= "" then off_words[#off_words + 1] = w end
end
local base = trim(f[9])

local vels = {}
for _, v in ipairs(split(f[5], ",")) do
  local n = tonumber(v)
  if n then vels[#vels + 1] = math.max(1, math.min(127, math.floor(n))) end
end
table.sort(vels)

if not (low and high and step and hold and tail) or low < 0 or high > 127 or low > high
    or step < 1 or hold <= 0 or tail < 0 or #vels == 0 or base == "" then
  msg("Alguna opcion no es valida. Revisa los numeros y vuelve a intentarlo.")
  return
end
low, high, step = math.floor(low), math.floor(high), math.floor(step)

local roots = {}
for n = low, high, step do roots[#roots + 1] = n end
if roots[#roots] ~= high then roots[#roots + 1] = high end

---------------------------------------------------------------------------------------------------
-- 3. Revisar una grabacion: "ok", "silencio", "saturada" o "falta".
---------------------------------------------------------------------------------------------------
local can_check = reaper.CalculateNormalization ~= nil

-- Pico (0..1) de `path` entre `from` y `to` segundos (0, 0 = todo el archivo).
local function peak(path, from, to)
  local src = reaper.PCM_Source_CreateFromFile(path)
  if not src then return nil end
  local gain = reaper.CalculateNormalization(src, 2, 0, from, to)
  reaper.PCM_Source_Destroy(src)
  if not gain or gain <= 0 or gain > 1e9 then return 0 end
  return 1 / gain
end

-- Cuanto se diferencian los dos lados en los primeros 2 s: 0 = mono; nil si no se puede medir.
local function width(path)
  if not reaper.PCM_Source_GetPeaks then return nil end
  local src = reaper.PCM_Source_CreateFromFile(path)
  if not src then return nil end
  local n = 2000
  local buf = reaper.new_array(n * 2 * 2)
  local got = reaper.PCM_Source_GetPeaks(src, 1000, 0.05, 2, n, 0, buf)
  reaper.PCM_Source_Destroy(src)
  local count = got & 0xFFFFF
  if count == 0 then return nil end
  local t = buf.table()
  local diff, sum = 0, 0
  for i = 0, count - 1 do
    local l = math.max(math.abs(t[i * 2 + 1]), math.abs(t[count * 2 + i * 2 + 1]))
    local r = math.max(math.abs(t[i * 2 + 2]), math.abs(t[count * 2 + i * 2 + 2]))
    diff, sum = diff + math.abs(l - r), sum + l + r
  end
  return diff / math.max(sum, 1e-12)
end

-- Estereo del sonido de prueba (se mide antes de grabar). Una toma que lo perdio no es el sonido
-- que suena en REAPER: el VST cambio (preset sin cargar, efectos apagados).
local ref_width = nil

local function check(path)
  if not reaper.file_exists(path) then return "falta" end
  if not can_check then return "ok" end
  local whole = peak(path, 0, 0)
  if not whole or whole < SILENT then return "silencio" end
  if whole >= FULL then return "saturada" end
  if ref_width and ref_width > 0.05 then
    local w = width(path)
    if w and w < ref_width * 0.3 then return "cambio" end
  end
  return "ok"
end

---------------------------------------------------------------------------------------------------
-- 4. Carpeta: nueva, o reparar la que ya existe.
---------------------------------------------------------------------------------------------------
reaper.RecursiveCreateDirectory(base, 0)
local folder = base .. "\\" .. name
local repair = false
if reaper.file_exists(folder .. "\\" .. name .. ".sfz") or reaper.EnumerateFiles(folder, 0) then
  local choice = reaper.ShowMessageBox(
    "La carpeta ya existe:\n" .. folder ..
    "\n\nSi = REPARAR: grabar solo las notas que faltan o salieron mal (usa las mismas opciones)." ..
    "\nNo = grabar todo en una carpeta nueva.", TITLE, 3)
  if choice == 2 then return end
  repair = (choice == 6)
  if not repair then
    local k = 2
    while reaper.file_exists(folder .. "\\" .. name .. ".sfz") or reaper.EnumerateFiles(folder, 0) do
      folder = base .. "\\" .. name .. " " .. k
      k = k + 1
    end
  end
end
reaper.RecursiveCreateDirectory(folder, 0)

-- Lo que hay que grabar.
local takes, todo = {}, {}
for _, root in ipairs(roots) do
  for _, vel in ipairs(vels) do
    local file = string.format("%s %03d v%03d.wav", name, root, vel)
    local take = { file = file, root = root, vel = vel, path = folder .. "\\" .. file }
    takes[#takes + 1] = take
    if not repair or check(take.path) ~= "ok" then todo[#todo + 1] = take end
  end
end

if #todo == 0 then
  msg("Todas las notas de esa carpeta ya estan bien. Solo se vuelve a escribir el archivo .sfz.")
else
  local minutes = math.ceil(#todo * (hold + tail) / 60)
  if reaper.ShowMessageBox(string.format(
      "Se van a grabar %d notas (unos %d minutos de audio), una por una.\n\nCarpeta:\n%s\n\n" ..
      "Antes de aceptar: el VST debe tener ya cargado tu sonido (toca una nota y escucha).\n" ..
      "Veras abrirse y cerrarse la ventana de render en cada nota: es normal.%s",
      #todo, minutes, folder,
      can_check and "" or "\n\nTu version de REAPER no permite revisar las grabaciones: actualizala."),
      TITLE, 1) ~= 1 then
    return
  end
end

---------------------------------------------------------------------------------------------------
-- 5. Guardar el estado que se cambia.
---------------------------------------------------------------------------------------------------
local num_keys = { "RENDER_SETTINGS", "RENDER_BOUNDSFLAG", "RENDER_STARTPOS", "RENDER_ENDPOS",
  "RENDER_SRATE", "RENDER_CHANNELS", "RENDER_TAILFLAG", "RENDER_ADDTOPROJ", "RENDER_NORMALIZE",
  "RENDER_DITHER" }
local str_keys = { "RENDER_FILE", "RENDER_PATTERN", "RENDER_FORMAT" }
local saved_num, saved_str = {}, {}
for _, key in ipairs(num_keys) do saved_num[key] = reaper.GetSetProjectInfo(0, key, 0, false) end
for _, key in ipairs(str_keys) do
  local _, v = reaper.GetSetProjectInfo_String(0, key, "", false)
  saved_str[key] = v
end

local saved_solo = {}
for i = 0, reaper.CountTracks(0) - 1 do
  local tr = reaper.GetTrack(0, i)
  saved_solo[tr] = reaper.GetMediaTrackInfo_Value(tr, "I_SOLO")
end

-- Efectos que se apagan mientras graba (los que el usuario nombro).
local switched_off = {}
local function switch_off(tr)
  for i = 0, reaper.TrackFX_GetCount(tr) - 1 do
    local _, fx = reaper.TrackFX_GetFXName(tr, i, "")
    fx = fx:lower()
    for _, w in ipairs(off_words) do
      if fx:find(w, 1, true) and reaper.TrackFX_GetEnabled(tr, i) then
        reaper.TrackFX_SetEnabled(tr, i, false)
        switched_off[#switched_off + 1] = { tr, i }
        break
      end
    end
  end
end
if #off_words > 0 then
  for _, tr in ipairs(tracks) do switch_off(tr) end
  switch_off(master)
end

-- El VST no se apaga y se vuelve a cargar entre notas: algunos (Rhodes Affair 2) cierran REAPER
-- al hacerlo. Al final de cada toma se le manda "silencio total", "notas fuera" y pedal arriba
-- por MIDI, para que la siguiente empiece limpia.

---------------------------------------------------------------------------------------------------
-- 6. Grabar una nota: un render de la nota sola, despues del final del proyecto.
---------------------------------------------------------------------------------------------------
for tr, _ in pairs(saved_solo) do reaper.SetMediaTrackInfo_Value(tr, "I_SOLO", 0) end
for _, tr in ipairs(tracks) do reaper.SetMediaTrackInfo_Value(tr, "I_SOLO", 1) end

local t0 = reaper.GetProjectLength(0) + 2.0
reaper.GetSetProjectInfo(0, "RENDER_SETTINGS", 0, true)   -- master
reaper.GetSetProjectInfo(0, "RENDER_BOUNDSFLAG", 0, true) -- tiempo a mano
reaper.GetSetProjectInfo(0, "RENDER_STARTPOS", t0, true)
reaper.GetSetProjectInfo(0, "RENDER_ENDPOS", t0 + hold + tail, true)
reaper.GetSetProjectInfo(0, "RENDER_SRATE", 48000, true)
reaper.GetSetProjectInfo(0, "RENDER_CHANNELS", 2, true)
reaper.GetSetProjectInfo(0, "RENDER_TAILFLAG", 0, true)
reaper.GetSetProjectInfo(0, "RENDER_ADDTOPROJ", 0, true)
reaper.GetSetProjectInfo(0, "RENDER_NORMALIZE", 0, true)
reaper.GetSetProjectInfo(0, "RENDER_DITHER", 0, true)
reaper.GetSetProjectInfo_String(0, "RENDER_FILE", folder, true)
reaper.GetSetProjectInfo_String(0, "RENDER_FORMAT", "ZXZhdxgAAA==", true) -- WAV 24 bits

local function render(take)
  os.remove(take.path) -- sin preguntar si se sobrescribe
  local items = {}
  for _, tr in ipairs(tracks) do
    local item = reaper.CreateNewMIDIItemInProj(tr, t0, t0 + hold + tail, false)
    local mt = reaper.GetActiveTake(item)
    local on = reaper.MIDI_GetPPQPosFromProjTime(mt, t0)
    local off = reaper.MIDI_GetPPQPosFromProjTime(mt, t0 + hold)
    reaper.MIDI_InsertNote(mt, false, false, on, off, 0, take.root, take.vel, false)
    local clean = reaper.MIDI_GetPPQPosFromProjTime(mt, t0 + hold + tail - 0.01)
    for _, cc in ipairs({ 64, 120, 123, 121 }) do
      reaper.MIDI_InsertCC(mt, false, false, clean, 0xB0, 0, cc, 0)
    end
    reaper.MIDI_Sort(mt)
    items[#items + 1] = item
  end
  reaper.GetSetProjectInfo_String(0, "RENDER_PATTERN", take.file:gsub("%.wav$", ""), true)
  -- File: Render project, using the most recent render settings, auto-close render dialog
  reaper.Main_OnCommand(42230, 0)
  for _, item in ipairs(items) do
    reaper.DeleteTrackMediaItem(reaper.GetMediaItem_Track(item), item)
  end
  return check(take.path)
end

-- Prueba antes de grabar: la fuerza mas alta en la nota mas baja, la del medio y la mas alta.
-- Si alguna pasa de -1 dB se baja el volumen de las pistas lo justo (queda a -3 dB) mientras se
-- graba, para que ninguna toma se sature. La del medio da el estereo de referencia.
local saved_vol = {}
for _, tr in ipairs(tracks) do saved_vol[tr] = reaper.GetMediaTrackInfo_Value(tr, "D_VOL") end
local lowered_db = 0
if #todo > 0 and can_check then
  local top = vels[#vels]
  local probe_roots = { roots[1], roots[(#roots + 1) // 2], roots[#roots] }
  local function probe(root)
    local file = string.format("%s prueba %03d.wav", name, root)
    local take = { file = file, root = root, vel = top, path = folder .. "\\" .. file }
    render(take)
    return take.path
  end
  -- Al reparar se usa la misma bajada que la primera vez (guardada en la carpeta), para que las
  -- tomas nuevas y las viejas queden al mismo nivel.
  local level_file = folder .. "\\nivel.txt"
  local gain = nil
  if repair then
    local lf = io.open(level_file, "r")
    if lf then gain = tonumber(lf:read("l") or ""); lf:close() end
  end
  if not gain then
    local loudest = 0
    for _, root in ipairs(probe_roots) do
      local path = probe(root)
      loudest = math.max(loudest, peak(path, 0, 0) or 0)
      os.remove(path)
    end
    gain = (loudest > 0.891) and (0.708 / loudest) or 1
    local lf = io.open(level_file, "w")
    if lf then lf:write(string.format("%.6f\n", gain)); lf:close() end
  end
  if gain < 1 then
    lowered_db = -20 * math.log(gain, 10)
    for _, tr in ipairs(tracks) do
      reaper.SetMediaTrackInfo_Value(tr, "D_VOL", saved_vol[tr] * gain)
    end
  end
  local mid = probe(probe_roots[2])
  ref_width = width(mid)
  os.remove(mid)
  -- Al reparar, tambien se graban otra vez las tomas que perdieron el sonido.
  if repair and ref_width then
    local queued = {}
    for _, take in ipairs(todo) do queued[take.file] = true end
    for _, take in ipairs(takes) do
      if not queued[take.file] and check(take.path) == "cambio" then todo[#todo + 1] = take end
    end
  end
end

-- Hasta tres intentos por nota.
local results, saturated, failed = {}, {}, {}
local missing_in_a_row = 0
for _, take in ipairs(todo) do
  local result = render(take)
  -- Sin archivo: el render se cancelo; no se insiste con esa nota.
  if result ~= "ok" and result ~= "falta" then
    result = render(take)
    if result ~= "ok" and result ~= "falta" then result = render(take) end
  end
  results[take.file] = result
  if result == "saturada" then saturated[#saturated + 1] = take end
  if result == "silencio" or result == "falta" or result == "cambio" then failed[#failed + 1] = take end
  -- Tres notas seguidas sin archivo: se cancelo el render.
  missing_in_a_row = (result == "falta") and missing_in_a_row + 1 or 0
  if missing_in_a_row >= 3 then break end
end

---------------------------------------------------------------------------------------------------
-- 7. Dejar el proyecto como estaba.
---------------------------------------------------------------------------------------------------
for tr, solo in pairs(saved_solo) do reaper.SetMediaTrackInfo_Value(tr, "I_SOLO", solo) end
for tr, vol in pairs(saved_vol) do reaper.SetMediaTrackInfo_Value(tr, "D_VOL", vol) end
for _, e in ipairs(switched_off) do reaper.TrackFX_SetEnabled(e[1], e[2], true) end
for _, key in ipairs(num_keys) do reaper.GetSetProjectInfo(0, key, saved_num[key], true) end
for _, key in ipairs(str_keys) do reaper.GetSetProjectInfo_String(0, key, saved_str[key], true) end
reaper.UpdateArrange()

---------------------------------------------------------------------------------------------------
-- 8. El instrumento SFZ, solo con las grabaciones buenas (y las saturadas, que suenan): cada
--    altura cubre las teclas hasta la mitad de sus vecinas; cada fuerza, desde la anterior + 1.
---------------------------------------------------------------------------------------------------
local good = {} -- good[root] = { take, ... } de menor a mayor fuerza
local good_roots = {}
for _, take in ipairs(takes) do
  local r = results[take.file] or check(take.path)
  if r == "ok" or r == "saturada" then
    if not good[take.root] then
      good[take.root] = {}
      good_roots[#good_roots + 1] = take.root
    end
    table.insert(good[take.root], take)
  end
end

if #good_roots == 0 then
  msg("No quedo ninguna grabacion buena en:\n" .. folder ..
    "\n\nRevisa que el VST suene en REAPER y que el render no se haya cancelado.")
  return
end

local lines = {
  "// " .. name .. " - grabado en REAPER con 'ND Lite - Samplear VST'",
  string.format("// %d alturas (%s a %s, cada %d), fuerzas %s, nota %.1f s + cola %.1f s",
    #roots, note_name(low), note_name(high), step, table.concat(vels, ","), hold, tail),
  "// Cada toma tiene dos regiones: la nota, y su cola (trigger=release) que empieza donde se",
  "// solto la tecla en la grabacion (offset). Al soltar la tecla en ND Lite suena esa cola.",
}
-- Cuadro donde se solto la tecla: el render empieza con la nota y va a 48 kHz.
local release_offset = math.floor(hold * 48000 + 0.5)
for i, root in ipairs(good_roots) do
  local lo_key = (i == 1) and 0 or ((good_roots[i - 1] + root) // 2 + 1)
  local hi_key = (i == #good_roots) and 127 or ((root + good_roots[i + 1]) // 2)
  local layers = good[root]
  for j, take in ipairs(layers) do
    local lo_vel = (j == 1) and 1 or (layers[j - 1].vel + 1)
    local hi_vel = (j == #layers) and 127 or take.vel
    lines[#lines + 1] = string.format(
      "<region> sample=%s lokey=%d hikey=%d pitch_keycenter=%d lovel=%d hivel=%d",
      take.file, lo_key, hi_key, root, lo_vel, hi_vel)
    if tail > 0 then
      lines[#lines + 1] = string.format(
        "<region> sample=%s lokey=%d hikey=%d pitch_keycenter=%d lovel=%d hivel=%d trigger=release offset=%d",
        take.file, lo_key, hi_key, root, lo_vel, hi_vel, release_offset)
    end
  end
end

local sfz_path = folder .. "\\" .. name .. ".sfz"
local out = io.open(sfz_path, "w")
if not out then
  msg("No se pudo escribir el archivo:\n" .. sfz_path)
  return
end
out:write(table.concat(lines, "\n"), "\n")
out:close()

local function names(list)
  local parts = {}
  for k = 1, math.min(#list, 12) do
    parts[#parts + 1] = note_name(list[k].root) .. " v" .. list[k].vel
  end
  if #list > 12 then parts[#parts + 1] = "..." end
  return table.concat(parts, ", ")
end

local report = "Listo. Instrumento guardado en:\n" .. sfz_path
if missing_in_a_row >= 3 then
  report = report .. "\n\nSe detuvo porque el render se cancelo. Ejecuta el script otra vez y elige REPARAR."
end
local changed = {}
for _, take in ipairs(failed) do
  if results[take.file] == "cambio" then changed[#changed + 1] = take end
end
if #changed > 0 then
  report = report .. string.format("\n\n%d notas perdieron el estereo de tu sonido y no entraron: %s." ..
    "\nEl VST cambio mientras grababa (preset sin cargar o efectos apagados). Revisa que suene" ..
    " como quieres y usa REPARAR.", #changed, names(changed))
end
if #failed > #changed then
  report = report .. string.format("\n\n%d notas salieron en silencio y no entraron." ..
    "\nPrueba REPARAR; si siguen igual, el VST deja de sonar en esas notas.", #failed - #changed)
end
if lowered_db > 0 then
  report = report .. string.format("\n\nTu sonido llegaba a 0 dB: se grabo %.1f dB mas bajo para que" ..
    " no se sature (el volumen de la pista ya volvio a como estaba).", lowered_db)
end
if #saturated > 0 then
  report = report .. string.format("\n\n%d notas llegaron a 0 dB (saturadas): %s." ..
    "\nBaja el volumen de la pista y usa REPARAR.", #saturated, names(saturated))
end
msg(report .. "\n\nEn ND Matrix 1 Lite: abre la lista del canal y pulsa \"Load SFZ...\".")
