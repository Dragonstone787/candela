-- Makes session.jsonl: runs the Voices of the Void mod (src/templates/votv.lua)
-- against stand-ins for UE4SS and the game, through a short session.
--   TEMP=<dir> lua5.4 session.lua ../../../src/templates/votv.lua
-- then copy <dir>\candela-votv.jsonl (one file name, backslash included) here as
-- session.jsonl.
local function obj(props, addr)
  props.IsValid = function() return true end
  props.GetAddress = function() return addr or tostring(props) end
  return props
end
local world = {}
function FindFirstOf(c) return world[c] or { IsValid = function() return false end } end
function FindAllOf(c) return world["all:" .. c] end
local loop
function LoopAsync(_, f) loop = f end
function ExecuteInGameThread(f) f() end
dofile(arg[1])

loop() -- the main menu
local slot = obj({ health = 100, maxHealth = 100, food = 60, sleep = 70 })
local red = obj({ isred = false })
local player = obj({ irradiation = 0, isBurning = false, dead = false, isExhausted_bool = false })
local gm = obj({ saveSlot = slot, isSleep = false, dreaming = false, redSky = red })
local cycle = obj({ isRaining = false, rainStrength = 0, isSnow = false, timeZ = 600, MaxTime = 1200, Day = 4 })
local alarm = obj({ active = false })
world.mainPlayer_C, world.mainGamemode_C, world.daynightCycle_C = player, gm, cycle
world["all:trigger_alarm_C"] = { alarm }
local steps = {
  function() end,                                        -- the save is loaded
  function() slot.health = 99.9 end,                     -- hunger, not damage
  function() slot.health = 70 end,                       -- a hit: 0.3 lost
  function() player.isBurning = true end,
  function() player.isBurning = false; slot.health = 60 end,
  function() cycle.isRaining = true; cycle.rainStrength = 0.6 end,
  function() world["all:lightningStrike_C"] = { obj({}, "0x10") } end,
  function() world["all:lightningStrike_C"] = {} end,
  function() alarm.active = true end,
  function() alarm.active = false; red.isred = true end,
  function() slot.food = 15 end,
  function() gm.isSleep = true end,
  function() gm.isSleep = false; slot.sleep = 100 end,
  function() player.irradiation = 12 end,
  function() slot.health = 0; player.dead = true end,
}
for _, step in ipairs(steps) do step(); loop() end
