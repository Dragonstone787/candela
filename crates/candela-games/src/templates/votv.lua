-- Candela for Voices of the Void: a UE4SS Lua mod that writes the game's state to a
-- file Candela follows (the "votv" adapter). It only reads the game; it changes
-- nothing, opens no network connection and starts no program.
--
-- Install: UE4SS in the game (see the adapter's description), then this file as
--   WindowsNoEditor\VotV\Binaries\Win64\Mods\CandelaTelemetry\Scripts\main.lua
-- and an empty file  Mods\CandelaTelemetry\enabled.txt
--
-- Each line written is one JSON document: the state now. A line is written when
-- something changed, and at least once a second while a world is loaded. The file
-- is %TEMP%\candela-votv.jsonl, started over when the game starts and when it
-- reaches 1 MiB.

local PATH = (os.getenv("TEMP") or os.getenv("TMP") or ".") .. "\\candela-votv.jsonl"
local MAX_BYTES = 1024 * 1024
local POLL_MS = 100
local HEARTBEAT_S = 1
-- A drop in health of at least this fraction within one poll counts as damage;
-- slower losses (hunger) don't.
local HIT_MIN = 0.01

local file, written = nil, 0
local last_line, last_write = nil, 0
local prev_health = nil
local hurt, lightning, strikes = 0, 0, {}
local pending = false

local function start_file()
  if file then file:close() end
  file = io.open(PATH, "w")
  written = 0
end

-- Reads a property, or nil when it doesn't exist in this version of the game.
local function get(obj, name)
  local ok, v = pcall(function() return obj[name] end)
  if ok then return v end
  return nil
end

local function valid(obj)
  if obj == nil then return false end
  local ok, v = pcall(function() return obj:IsValid() end)
  return ok and v == true
end

local function num(v)
  if type(v) == "boolean" then return v and 1 or 0 end
  if type(v) == "number" and v == v and v ~= math.huge and v ~= -math.huge then return v end
  return nil
end

local function round(v, digits)
  if v == nil then return nil end
  local m = 10 ^ digits
  return math.floor(v * m + 0.5) / m
end

local function find_all(class)
  local ok, list = pcall(FindAllOf, class)
  if ok and type(list) == "table" then return list end
  return {}
end

local function find_first(class)
  local ok, obj = pcall(FindFirstOf, class)
  if ok and valid(obj) then return obj end
  return nil
end

-- The state now, as a list of {key, value} in a fixed order.
local function sample()
  local player = find_first("mainPlayer_C")
  local gm = find_first("mainGamemode_C")
  if not (player and gm) then
    prev_health = nil
    strikes = {}
    return { { "world", 0 } }
  end
  local s = { { "world", 1 } }
  local function put(key, value) if value ~= nil then s[#s + 1] = { key, value } end end

  local slot = get(gm, "saveSlot")
  if valid(slot) then
    local health, max = num(get(slot, "health")), num(get(slot, "maxHealth"))
    if health and max and max > 0 then
      local frac = math.max(0, health / max)
      if prev_health and prev_health - frac >= HIT_MIN then
        hurt = hurt + (prev_health - frac)
      end
      prev_health = frac
      put("health", round(frac, 3))
    end
    put("food", round(num(get(slot, "food")), 1))
    put("sleep", round(num(get(slot, "sleep")), 1))
  end
  put("radiation", round(num(get(player, "irradiation")), 1))
  put("burning", num(get(player, "isBurning")))
  put("dead", num(get(player, "dead")))
  put("exhausted", num(get(player, "isExhausted_bool")))
  put("sleeping", num(get(gm, "isSleep")))
  put("dreaming", num(get(gm, "dreaming")))

  local red = get(gm, "redSky")
  put("red_sky", (valid(red) and get(red, "isred") == true) and 1 or 0)

  local cycle = find_first("daynightCycle_C")
  if cycle then
    put("rain", num(get(cycle, "isRaining")))
    put("rain_strength", round(num(get(cycle, "rainStrength")), 2))
    put("snow", num(get(cycle, "isSnow")))
    local t, len = num(get(cycle, "timeZ")), num(get(cycle, "MaxTime"))
    if t and len and len > 0 then put("hour", round(t / len * 24, 1)) end
    local day = num(get(cycle, "Day"))
    if day then put("day", day); put("detail", "Day " .. math.floor(day)) end
  end

  local alarm = 0
  for _, a in ipairs(find_all("trigger_alarm_C")) do
    if valid(a) and get(a, "active") == true then alarm = 1 end
  end
  put("alarm", alarm)

  -- Each strike is an actor of its own: a new one is a new strike.
  local seen = {}
  for _, l in ipairs(find_all("lightningStrike_C")) do
    if valid(l) then
      local ok, addr = pcall(function() return l:GetAddress() end)
      if ok and addr then
        seen[addr] = true
        if not strikes[addr] then lightning = lightning + 1 end
      end
    end
  end
  strikes = seen

  put("hurt", round(hurt, 3))
  put("lightning", lightning)
  return s
end

local function encode(s)
  local parts = {}
  for i, kv in ipairs(s) do
    local k, v = kv[1], kv[2]
    if type(v) == "string" then
      v = '"' .. v:gsub('[%c"\\]', "") .. '"'
    elseif math.type(v) == "integer" or v == math.floor(v) then
      v = string.format("%d", math.floor(v))
    else
      v = string.format("%.3f", v):gsub("0+$", "")
    end
    parts[i] = '"' .. k .. '":' .. v
  end
  return "{" .. table.concat(parts, ",") .. "}"
end

local function poll()
  local line = encode(sample())
  local now = os.time()
  if line == last_line and now - last_write < HEARTBEAT_S then return end
  if not file or written > MAX_BYTES then start_file() end
  if not file then return end
  file:write(line, "\n")
  file:flush()
  written = written + #line + 1
  last_line, last_write = line, now
end

start_file()
LoopAsync(POLL_MS, function()
  -- Game objects are read on the game thread; one poll at a time.
  if not pending then
    pending = true
    ExecuteInGameThread(function()
      local ok, err = pcall(poll)
      if not ok then print("[Candela] " .. tostring(err) .. "\n") end
      pending = false
    end)
  end
  return false
end)
print("[Candela] writing the game's state to " .. PATH .. "\n")
