-- Run against a fake Hyprland API, without touching the desktop.
local speed, zoom, device, gesture
hl = {
  device = function(spec) device = spec end,
  gesture = function(spec) gesture = spec end,
}
local original = io.open
io.open = function()
  return {
    lines = function()
      return ("pointer_speed = " .. speed .. " # test\nzoom_enabled = " .. zoom .. "\n"):gmatch("[^\n]+")
    end,
    close = function() end
  }
end
for _, test in ipairs({{0, -1}, {50, 0}, {56, 0.12}, {100, 1}}) do
  speed, zoom, gesture = test[1], "false", nil
  dofile("packaging/touchpad.lua")
  assert(device.name == "pinch-proxy-touchpad")
  assert(math.abs(device.sensitivity - test[2]) < 0.000001)
  assert(gesture == nil)
end
zoom = "true"
dofile("packaging/touchpad.lua")
assert(gesture.action == "cursor_zoom")
io.open = original
print("Hyprland device settings OK")
