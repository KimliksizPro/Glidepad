-- Glidepad owns only its virtual device. Keep external mice unchanged.
local sensitivity, zoom = 56, false
local file = io.open(os.getenv("HOME") .. "/.config/synaptics-pinch-proxy/config.toml", "r")
if file then
  for line in file:lines() do
    local setting = line:gsub("#.*$", "")
    local speed = tonumber(setting:match("^%s*pointer_speed%s*=%s*(%d+)%s*$"))
    if speed and speed <= 100 then sensitivity = speed end
    if setting:match("^%s*zoom_enabled%s*=%s*true%s*$") then zoom = true end
  end
  file:close()
end

hl.device({
  name = "pinch-proxy-touchpad",
  accel_profile = "adaptive",
  sensitivity = (sensitivity - 50) / 50,
  disable_while_typing = true,
  tap_and_drag = true,
  drag_lock = 1,
})

if zoom then
  hl.gesture({ fingers = 2, direction = "pinch", action = "cursor_zoom", zoom_level = 1, mode = "live" })
end
