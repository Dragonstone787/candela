//! Example adapter definitions for the website's "new adapter" menu: one complete,
//! working example per adapter type.

use serde_json::{Value, json};

/// The Counter-Strike 2 game-state-integration file the `http_push` example needs.
const CS2_CFG: &str = r#""Candela"
{
  "uri" "http://127.0.0.1:7733/api/adapters/cs2/push"
  "timeout" "1.1"
  "buffer" "0.0"
  "throttle" "0.1"
  "heartbeat" "5.0"
  "auth"
  {
    "token" "TOKEN"
  }
  "data"
  {
    "provider" "1"
    "map" "1"
    "round" "1"
    "player_id" "1"
    "player_state" "1"
    "player_match_stats" "1"
  }
}"#;

/// The Export.lua addition the `udp_json` example needs.
const DCS_EXPORT_LUA: &str = r#"-- Candela: sends your aircraft's values to Candela (adapter "dcs").
local candela = {}
local candela_start, candela_frame, candela_stop = LuaExportStart, LuaExportAfterNextFrame, LuaExportStop

LuaExportStart = function()
  if candela_start then candela_start() end
  package.path = package.path .. ";" .. lfs.currentdir() .. "/LuaSocket/?.lua"
  package.cpath = package.cpath .. ";" .. lfs.currentdir() .. "/LuaSocket/?.dll"
  local socket = require("socket")
  candela.json = loadfile("Scripts\\JSON.lua")()
  candela.udp = socket.udp()
  candela.udp:settimeout(0)
  candela.udp:setpeername("127.0.0.1", 4123)
  candela.next = 0
end

LuaExportAfterNextFrame = function()
  if candela_frame then candela_frame() end
  if not candela.udp then return end
  local t = LoGetModelTime()
  if t < candela.next then return end
  candela.next = t + 0.1
  local me = LoGetSelfData() or {}
  local acc = LoGetAccelerationUnits() or {}
  local rpm = (LoGetEngineInfo() or {}).RPM or {}
  local mech = LoGetMechInfo() or {}
  candela.udp:send(candela.json:encode({
    aircraft = me.Name,
    ias = LoGetIndicatedAirSpeed(),
    altitude = LoGetAltitudeAboveSeaLevel(),
    g = acc.y,
    rpm = math.max(rpm.left or 0, rpm.right or 0),
    gear = mech.gear and mech.gear.value,
    flaps = mech.flaps and mech.flaps.value,
    airbrake = mech.speedbrakes and mech.speedbrakes.value,
  }))
end

LuaExportStop = function()
  if candela_stop then candela_stop() end
  if candela.udp then candela.udp:close() end
  candela.udp = nil
end"#;

/// The UE4SS Lua mod the Voices of the Void example needs: it writes the game's
/// state to a file, one JSON line per change.
pub(crate) const VOTV_MOD_LUA: &str = include_str!("templates/votv.lua");

/// The Python program of the `script` example: follows Elite Dangerous's
/// `Status.json` and journal files and prints Candela's line protocol.
pub(crate) const ELITE_SCRIPT: &str = r#"import glob, json, os, sys, time

folder = os.environ.get("ED_JOURNAL_DIR") or os.path.join(
    os.path.expanduser("~"), "Saved Games", "Frontier Developments", "Elite Dangerous")
FLAGS = {"docked": 0, "landed": 1, "gear": 2, "shields": 3, "supercruise": 4, "hardpoints": 6,
         "lights": 8, "scooping": 11, "low_fuel": 19, "overheating": 20, "in_danger": 22,
         "interdicted": 23}
EVENTS = {"Died": "died", "Bounty": "kill", "FactionKillBond": "kill", "UnderAttack": "under_attack",
          "FSDJump": "jump", "Docked": "docked", "Interdicted": "interdicted",
          "HeatWarning": "heat_warning"}

def send(obj):
    print(json.dumps(obj), flush=True)

def entries(data):
    for line in data.splitlines():
        try:
            yield json.loads(line)
        except ValueError:
            pass

if not os.path.isdir(folder):
    print("journal folder not found: %s (set ED_JOURNAL_DIR)" % folder, file=sys.stderr, flush=True)
journal, pos, last, next_beat = None, 0, None, 0.0
while True:
    try:
        with open(os.path.join(folder, "Status.json"), encoding="utf-8") as f:
            status = json.load(f)
        flags = int(status.get("Flags") or 0)
        values = {name: (flags >> bit) & 1 for name, bit in FLAGS.items()}
        values["fuel"] = float((status.get("Fuel") or {}).get("FuelMain") or 0)
        if values != last or time.time() >= next_beat:
            send({"signals": values})
            send({"status": {"in_match": flags != 0}})
            last, next_beat = values, time.time() + 2
    except (OSError, ValueError):
        pass
    logs = sorted(glob.glob(os.path.join(folder, "Journal.*.log")), key=os.path.getmtime)
    if logs and logs[-1] != journal:
        journal = logs[-1]
        with open(journal, "rb") as f:
            data = f.read()
        pos = data.rfind(b"\n") + 1
        systems = [e["StarSystem"] for e in entries(data[:pos]) if e.get("StarSystem")]
        if systems:
            send({"status": {"detail": systems[-1]}})
    if journal:
        try:
            with open(journal, "rb") as f:
                f.seek(pos)
                data = f.read()
            cut = data.rfind(b"\n") + 1
            pos += cut
            for e in entries(data[:cut]):
                name = e.get("event")
                if e.get("StarSystem"):
                    send({"status": {"detail": e["StarSystem"]}})
                if name == "ShieldState":
                    send({"event": "shields_up" if e.get("ShieldsUp") else "shields_down"})
                elif name == "HullDamage":
                    send({"event": "hull_damage", "value": round(1 - float(e.get("Health", 1)), 3)})
                elif name in EVENTS:
                    send({"event": EVENTS[name], "text": e.get("Target_Localised") or e.get("Target") or name})
        except OSError:
            pass
    time.sleep(0.1)
"#;

/// Example adapter definitions, at least one per type.
pub(crate) fn templates() -> Vec<Value> {
    let mut list = vec![ets2(), ats(), cs2(), dcs(), forza(), elite_journal(), elite(), votv()];
    list.extend(FILES.iter().filter_map(|text| serde_json::from_str(text).ok()));
    list
}

/// Templates kept as adapter files of their own (each one is tested to parse).
const FILES: &[&str] = &[
    include_str!("templates/dota2.json"),
    include_str!("templates/rocket_league.json"),
    include_str!("templates/f1_25.json"),
    include_str!("templates/forza_motorsport.json"),
    include_str!("templates/minecraft.json"),
    include_str!("templates/beamng.json"),
    include_str!("templates/wreckfest2.json"),
    include_str!("templates/forza_horizon6.json"),
    include_str!("templates/ea_wrc.json"),
    include_str!("templates/dirt_rally2.json"),
    include_str!("templates/live_for_speed.json"),
    include_str!("templates/raceroom.json"),
    include_str!("templates/automobilista2.json"),
    include_str!("templates/assetto_corsa.json"),
    include_str!("templates/assetto_corsa_competizione.json"),
    include_str!("templates/fallout4.json"),
    include_str!("templates/guild_wars2.json"),
    include_str!("templates/eve_online.json"),
    include_str!("templates/swtor.json"),
    include_str!("templates/path_of_exile.json"),
    include_str!("templates/path_of_exile2.json"),
];

/// A rule condition: only while the player is not spectating someone else.
fn cs2_me() -> Value {
    json!({ "path": "/player/steamid", "equals_path": "/provider/steamid" })
}

fn cs2() -> Value {
    let me = cs2_me;
    json!({
        "id": "cs2",
        "name": "Counter-Strike 2",
        "type": "http_push",
        "description": format!(
            "Counter-Strike 2 through its game state integration (Valve's official interface for \
             lighting and overlays). Save the text below as gamestate_integration_candela.cfg in the \
             game's cfg folder (Steam/steamapps/common/Counter-Strike Global Offensive/game/csgo/cfg/) \
             and restart the game. Once the game is added, the text holds this data source's push token \
             in place of TOKEN. If you make a new token, or change the data source's id or Candela's \
             address, save the file again. Your kills and damage only count while you play, not while you \
             spectate a teammate.\n\n{CS2_CFG}"
        ),
        "enabled": true,
        "process": "cs2.exe",
        "steam_app": 730,
        "stale_ms": 15000,
        "in_match": "/round/phase",
        "detail": "/map/name",
        "signals": [
            { "name": "health", "path": "/player/state/health", "scale": 0.01, "when": me(),
              "description": "Health", "unit": "", "range": [0, 1] },
            { "name": "armor", "path": "/player/state/armor", "scale": 0.01, "when": me(),
              "description": "Armor", "unit": "", "range": [0, 1] },
            { "name": "flashed", "path": "/player/state/flashed", "scale": 0.00392157, "when": me(),
              "description": "How blinded by a flashbang you are", "unit": "", "range": [0, 1] },
            { "name": "burning", "path": "/player/state/burning", "scale": 0.00392157, "when": me(),
              "description": "Standing in fire", "unit": "", "range": [0, 1] },
            { "name": "money", "path": "/player/state/money", "when": me(),
              "description": "Money", "unit": "$", "range": [0, 16000] },
            { "name": "round_kills", "path": "/player/state/round_kills", "when": me(),
              "description": "Your kills this round", "unit": "", "range": [0, 5] },
            { "name": "kills", "path": "/player/match_stats/kills", "when": me(),
              "description": "Your kills this match", "unit": "", "range": [0, 30] },
            { "name": "ct_score", "path": "/map/team_ct/score",
              "description": "Rounds won by the counter-terrorists", "unit": "", "range": [0, 13] },
            { "name": "t_score", "path": "/map/team_t/score",
              "description": "Rounds won by the terrorists", "unit": "", "range": [0, 13] }
        ],
        "events": [
            { "name": "kill", "path": "/player/match_stats/kills", "on": "increase", "when": me(),
              "description": "You got a kill" },
            { "name": "headshot", "path": "/player/state/round_killhs", "on": "increase", "when": me(),
              "description": "You got a headshot kill" },
            { "name": "hurt", "path": "/player/state/health", "on": "decrease", "scale": 0.01,
              "cooldown_ms": 250, "when": me(),
              "description": "You took damage; the value is the health lost (0 to 1)" },
            { "name": "low_health", "path": "/player/state/health", "on": "below", "threshold": 30,
              "cooldown_ms": 5000, "when": me(), "description": "Your health dropped below 30" },
            { "name": "died", "path": "/player/state/health", "on": "below", "threshold": 1,
              "when": me(), "description": "You died" },
            { "name": "flashed", "path": "/player/state/flashed", "on": "above", "threshold": 200,
              "cooldown_ms": 1000, "when": me(), "description": "You were blinded by a flashbang" },
            { "name": "mvp", "path": "/player/match_stats/mvps", "on": "increase", "when": me(),
              "description": "You were the round's MVP" },
            { "name": "round_start", "path": "/round/phase", "on": "match", "pattern": "^live$",
              "description": "The round started (freeze time ended)" },
            { "name": "round_won", "path": "/map/team_ct/score", "on": "increase",
              "when": { "path": "/player/team", "equals": "CT" }, "description": "Your team won the round" },
            { "name": "round_won", "path": "/map/team_t/score", "on": "increase",
              "when": { "path": "/player/team", "equals": "T" } },
            { "name": "round_lost", "path": "/map/team_t/score", "on": "increase",
              "when": { "path": "/player/team", "equals": "CT" }, "description": "Your team lost the round" },
            { "name": "round_lost", "path": "/map/team_ct/score", "on": "increase",
              "when": { "path": "/player/team", "equals": "T" } },
            { "name": "bomb_planted", "path": "/round/bomb", "on": "match", "pattern": "^planted$",
              "description": "The bomb was planted" },
            { "name": "bomb_exploded", "path": "/round/bomb", "on": "match", "pattern": "^exploded$",
              "description": "The bomb exploded" },
            { "name": "bomb_defused", "path": "/round/bomb", "on": "match", "pattern": "^defused$",
              "description": "The bomb was defused" }
        ]
    })
}

fn ets2() -> Value {
    truck("ets2", "Euro Truck Simulator 2", "eurotrucks2.exe", 227300)
}

fn ats() -> Value {
    truck("ats", "American Truck Simulator", "amtrucks.exe", 270880)
}

/// One of the two truck games, which the same server reads.
fn truck(id: &str, name: &str, process: &str, steam_app: u32) -> Value {
    let lamp = |name: &str, path: &str, description: &str| {
        json!({ "name": name, "path": path, "description": description, "unit": "", "range": [0, 1] })
    };
    json!({
        "id": id,
        "name": name,
        "type": "http_poll",
        "description": format!("{name} through the ETS2 Telemetry Server \
            (github.com/Funbit/ets2-telemetry-server), which reads the game's official telemetry SDK. \
            Install the server, run it once so it installs its plugin into the game, and keep it running \
            while you play. The blinker signals follow the lamps on the dashboard, so LEDs bound to them \
            blink with the truck."),
        "enabled": true,
        "process": process,
        "steam_app": steam_app,
        "url": "http://127.0.0.1:25555/api/ets2/telemetry",
        "interval_ms": 100,
        "timeout_ms": 500,
        "in_match": "/game/connected",
        "detail": "/truck/make",
        "signals": [
            { "name": "speed", "path": "/truck/speed", "description": "Speed", "unit": "km/h", "range": [0, 120] },
            { "name": "rpm", "path": "/truck/engineRpm", "description": "Engine speed", "unit": "rpm", "range": [0, 2500] },
            { "name": "throttle", "path": "/truck/gameThrottle", "description": "Throttle", "unit": "", "range": [0, 1] },
            { "name": "brake", "path": "/truck/gameBrake", "description": "Brake", "unit": "", "range": [0, 1] },
            { "name": "gear", "path": "/truck/displayedGear", "description": "Gear (0 neutral, below 0 reverse)",
              "unit": "", "range": [-2, 12] },
            { "name": "fuel", "path": "/truck/fuel", "description": "Fuel in the tank", "unit": "l", "range": [0, 1000] },
            lamp("blinker_left", "/truck/blinkerLeftOn", "Left blinker lamp (1 while lit)"),
            lamp("blinker_right", "/truck/blinkerRightOn", "Right blinker lamp (1 while lit)"),
            lamp("beacon", "/truck/lightsBeaconOn", "Beacon lights"),
            lamp("brake_lights", "/truck/lightsBrakeOn", "Brake lights"),
            lamp("high_beam", "/truck/lightsBeamHighOn", "High beam"),
            { "name": "engine_wear", "path": "/truck/wearEngine", "description": "Engine wear",
              "unit": "", "range": [0, 1] }
        ],
        "events": [
            { "name": "engine_start", "path": "/truck/engineOn", "on": "above", "threshold": 0.5,
              "description": "The engine was started" },
            { "name": "engine_stop", "path": "/truck/engineOn", "on": "below", "threshold": 0.5,
              "description": "The engine was stopped" },
            { "name": "fuel_warning", "path": "/truck/fuelWarningOn", "on": "above", "threshold": 0.5,
              "description": "The low fuel warning came on" },
            { "name": "parking_brake", "path": "/truck/parkBrakeOn", "on": "above", "threshold": 0.5,
              "description": "The parking brake was set" },
            { "name": "paused", "path": "/game/paused", "on": "above", "threshold": 0.5,
              "description": "The game was paused" }
        ]
    })
}

fn dcs() -> Value {
    json!({
        "id": "dcs",
        "name": "DCS World",
        "type": "udp_json",
        "description": format!(
            "DCS World through its official Lua export interface. Add the script below to \
             Saved Games/DCS/Scripts/Export.lua (create the file if it does not exist; keep anything \
             already in it). It sends your aircraft's values ten times a second to 127.0.0.1:4123. \
             Multiplayer servers can turn the export of aircraft data off.\n\n{DCS_EXPORT_LUA}"
        ),
        "enabled": true,
        "process": "DCS.exe",
        "steam_app": 223750,
        "bind": "127.0.0.1:4123",
        "stale_ms": 3000,
        "in_match": "/aircraft",
        "detail": "/aircraft",
        "signals": [
            { "name": "speed", "path": "/ias", "scale": 3.6, "description": "Indicated airspeed",
              "unit": "km/h", "range": [0, 1000] },
            { "name": "altitude", "path": "/altitude", "description": "Altitude above sea level",
              "unit": "m", "range": [0, 10000] },
            { "name": "g_load", "path": "/g", "description": "G-load", "unit": "G", "range": [0, 9] },
            { "name": "rpm", "path": "/rpm", "scale": 0.01, "description": "Engine RPM (fraction of the maximum)",
              "unit": "", "range": [0, 1] },
            { "name": "gear", "path": "/gear", "description": "Landing gear (0 up, 1 down)", "unit": "", "range": [0, 1] },
            { "name": "flaps", "path": "/flaps", "description": "Flaps", "unit": "", "range": [0, 1] },
            { "name": "airbrake", "path": "/airbrake", "description": "Air brake", "unit": "", "range": [0, 1] }
        ],
        "events": [
            { "name": "gear_down", "path": "/gear", "on": "above", "threshold": 0.9, "description": "Gear down and locked" },
            { "name": "gear_up", "path": "/gear", "on": "below", "threshold": 0.1, "description": "Gear up" },
            { "name": "high_g", "path": "/g", "on": "above", "threshold": 7, "cooldown_ms": 2000,
              "description": "Pulling more than 7 G" },
            { "name": "airbrake_out", "path": "/airbrake", "on": "above", "threshold": 0.5,
              "description": "Air brake extended" }
        ]
    })
}

/// Forza Horizon 5's "Data Out" telemetry: Turn 10's published packet format
/// (the "Sled" values, then the "Dash" values), which Forza Horizon 4 and 5 send
/// with 12 more bytes between the two, so their Dash values start at 244 and a
/// datagram has 324 bytes. Forza Motorsport 7 (311 bytes) and Forza Motorsport
/// (2023, 331 bytes, with tire wear and the track after the Dash values) have
/// the Dash values from offset 232.
fn forza() -> Value {
    let v = |name: &str, offset: u32, ty: &str, description: &str, unit: &str, range: [f64; 2]| {
        json!({ "name": name, "offset": offset, "type": ty, "description": description,
                "unit": unit, "range": range })
    };
    let scaled = |name: &str, offset: u32, ty: &str, scale: f64, description: &str, unit: &str, range: [f64; 2]| {
        json!({ "name": name, "offset": offset, "type": ty, "scale": scale,
                "description": description, "unit": unit, "range": range })
    };
    // Dash values: 232 in Forza Motorsport, 244 in Forza Horizon 4 and 5.
    let d = |offset: u32| 244 + offset - 232;
    json!({
        "id": "forza",
        "name": "Forza Horizon 5",
        "type": "udp_binary",
        "description": "Forza Horizon 5 through its Data Out telemetry. In the game: Settings, HUD and \
            Gameplay, Data Out On, Data Out IP Address 127.0.0.1, Data Out IP Port 5300. The game sends \
            324-byte datagrams in Turn 10's Data Out format (the values of the \"Sled\" format, then \
            those of the \"Dash\" format). Forza Horizon 4 sends the same (set process to \
            ForzaHorizon4.exe). For Forza Motorsport (2023) and Forza Motorsport 7 (packet format \
            \"Car Dash\"), subtract 12 from every offset from 244 on, set length to [331, 311] and \
            process to the game's program. The Microsoft Store versions of Forza Horizon 4 and Forza \
            Motorsport 7 may need a loopback exemption before they can send to 127.0.0.1.",
        "enabled": true,
        "process": "ForzaHorizon5.exe",
        "steam_app": 1551360,
        "bind": "127.0.0.1:5300",
        "length": 324,
        "stale_ms": 2000,
        "in_match": "/race_on",
        "layout": [
            v("race_on", 0, "i32le", "1 when a race is on, 0 in menus or when stopped", "", [0.0, 1.0]),
            v("max_rpm", 8, "f32le", "The engine's highest RPM", "rpm", [0.0, 10000.0]),
            v("rpm", 16, "f32le", "Engine RPM", "rpm", [0.0, 10000.0]),
            scaled("g_lateral", 20, "f32le", 0.1019716, "Sideways acceleration (right is positive)", "G", [-3.0, 3.0]),
            scaled("g_longitudinal", 28, "f32le", 0.1019716, "Acceleration forwards (braking is negative)", "G", [-3.0, 3.0]),
            v("slip_rear_left", 188, "f32le", "Rear left tire slip (above 1 the tire lets go)", "", [0.0, 2.0]),
            v("slip_rear_right", 192, "f32le", "Rear right tire slip (above 1 the tire lets go)", "", [0.0, 2.0]),
            scaled("speed", d(244), "f32le", 3.6, "Speed", "km/h", [0.0, 400.0]),
            scaled("power", d(248), "f32le", 0.001, "Engine power", "kW", [0.0, 1000.0]),
            v("boost", d(272), "f32le", "Turbo boost", "", [0.0, 30.0]),
            v("fuel", d(276), "f32le", "Fuel left (0 to 1)", "", [0.0, 1.0]),
            v("lap", d(300), "u16le", "Lap number", "", [0.0, 10.0]),
            v("position", d(302), "u8", "Race position", "", [1.0, 12.0]),
            scaled("throttle", d(303), "u8", 0.00392157, "Throttle", "", [0.0, 1.0]),
            scaled("brake", d(304), "u8", 0.00392157, "Brake", "", [0.0, 1.0]),
            scaled("handbrake", d(306), "u8", 0.00392157, "Handbrake", "", [0.0, 1.0]),
            v("gear", d(307), "u8", "Gear", "", [0.0, 10.0]),
            scaled("steer", d(308), "i8", 0.007874016, "Steering (-1 to 1)", "", [-1.0, 1.0])
        ],
        "events": [
            { "name": "race_start", "path": "/race_on", "on": "above", "threshold": 0.5,
              "description": "A race (or a drive) started" },
            { "name": "race_end", "path": "/race_on", "on": "below", "threshold": 0.5,
              "description": "Back in a menu, or stopped" },
            { "name": "lap", "path": "/lap", "on": "increase", "description": "A new lap started" },
            { "name": "hard_braking", "path": "/g_longitudinal", "on": "below", "threshold": -1.0,
              "cooldown_ms": 2000, "description": "Braking harder than 1 G" }
        ]
    })
}

/// Elite Dangerous's journal, followed directly: one JSON object per line, a
/// new file every session (Frontier's journal documentation describes the
/// events).
fn elite_journal() -> Value {
    let event = |name: &str, events: &str, description: &str| {
        json!({ "name": name, "path": "/event", "on": "match", "pattern": format!("^({events})$"),
                "description": description })
    };
    let when = |event: &str| json!({ "path": "/event", "equals": event });
    json!({
        "id": "elite_journal",
        "name": "Elite Dangerous (journal)",
        "type": "file",
        "description": "Elite Dangerous through the journal the game writes for companion apps: one \
            line per event, a new file every session. Candela follows the newest journal and reads \
            each new line as it is written; nothing runs, so this also works while Candela has \
            administrator rights. If your journal is somewhere else (another drive, or under Proton: \
            steamapps/compatdata/359320/pfx/drive_c/users/steamuser/Saved Games/Frontier \
            Developments/Elite Dangerous), change path.",
        "enabled": true,
        "process": "EliteDangerous64.exe",
        "steam_app": 359320,
        "path": "%USERPROFILE%\\Saved Games\\Frontier Developments\\Elite Dangerous\\Journal.*.log",
        "detail": "/StarSystem",
        "signals": [
            { "name": "hull", "path": "/Health", "when": when("HullDamage"),
              "description": "Hull left after the last hit", "unit": "", "range": [0, 1] },
            { "name": "fuel", "path": "/FuelLevel", "description": "Fuel in the main tank after the last jump",
              "unit": "t", "range": [0, 32] },
            { "name": "jump_distance", "path": "/JumpDist", "description": "Length of the last jump",
              "unit": "ly", "range": [0, 100] }
        ],
        "events": [
            event("kill", "Bounty|FactionKillBond|CapShipBond", "You destroyed a ship (bounty or combat bond)"),
            event("died", "Died", "Your ship was destroyed"),
            event("hull_damage", "HullDamage", "Your hull was damaged"),
            { "name": "shields_down", "path": "/ShieldsUp", "on": "match", "pattern": "^false$",
              "when": when("ShieldState"), "description": "Your shields failed" },
            { "name": "shields_up", "path": "/ShieldsUp", "on": "match", "pattern": "^true$",
              "when": when("ShieldState"), "description": "Your shields came back" },
            event("under_attack", "UnderAttack", "You are under attack"),
            event("interdicted", "Interdicted", "You were interdicted"),
            event("jump", "FSDJump", "Hyperspace jump completed"),
            event("docked", "Docked", "Docked"),
            event("undocked", "Undocked", "Undocked"),
            event("heat_warning", "HeatWarning", "Heat warning")
        ]
    })
}

/// Voices of the Void through a UE4SS Lua mod (the game has no telemetry of its
/// own). The property names are the game's own, as the open-source Multivoid
/// co-op mod reads them; a later game version may rename some, which leaves
/// their values out of the lines and the rest working.
fn votv() -> Value {
    let flag = |name: &str, path: &str, description: &str| {
        json!({ "name": name, "path": path, "description": description, "unit": "", "range": [0, 1] })
    };
    let on = |name: &str, path: &str, description: &str| {
        json!({ "name": name, "path": path, "on": "above", "threshold": 0.5, "description": description })
    };
    let off = |name: &str, path: &str, description: &str| {
        json!({ "name": name, "path": path, "on": "below", "threshold": 0.5, "description": description })
    };
    json!({
        "id": "votv",
        "name": "Voices of the Void",
        "type": "file",
        "description": format!(
            "Voices of the Void through a small UE4SS Lua mod that writes the game's state to \
             %TEMP%\\candela-votv.jsonl, which Candela follows. The mod only reads the game. To \
             install it:\n\
             1. Install UE4SS: from the unreal_shimloader package on Thunderstore, copy the contents \
             of its UE4SS folder next to VotV-Win64-Shipping.exe (WindowsNoEditor\\VotV\\Binaries\\Win64). \
             If you already use mods through a mod manager, UE4SS is there already.\n\
             2. In that folder, create Mods\\CandelaTelemetry\\Scripts\\main.lua with the script below, \
             and an empty file Mods\\CandelaTelemetry\\enabled.txt.\n\
             3. Start the game. The UE4SS console shows \"[Candela] writing the game's state to ...\".\n\
             The game is in alpha: an update can rename what the mod reads, and then those values \
             stay empty while the rest works.\n\n{VOTV_MOD_LUA}"
        ),
        "enabled": true,
        "process": "VotV-Win64-Shipping.exe",
        "path": "%TEMP%\\candela-votv.jsonl",
        "stale_ms": 5000,
        "in_match": "/world",
        "detail": "/detail",
        "signals": [
            { "name": "health", "path": "/health", "description": "Health, as a fraction of the maximum",
              "unit": "", "range": [0, 1] },
            { "name": "food", "path": "/food", "scale": 0.01, "description": "Food (1 full, 0 starving)",
              "unit": "", "range": [0, 1] },
            { "name": "sleep", "path": "/sleep", "scale": 0.01, "description": "Rest (1 rested, 0 exhausted)",
              "unit": "", "range": [0, 1] },
            { "name": "radiation", "path": "/radiation", "description": "Radiation taken (the game's own value)",
              "unit": "", "range": [0, 100] },
            { "name": "hour", "path": "/hour", "description": "Time of day in the game", "unit": "h",
              "range": [0, 24] },
            { "name": "rain_strength", "path": "/rain_strength", "description": "How hard it rains (the game's own value)",
              "unit": "", "range": [0, 1] },
            flag("burning", "/burning", "1 while you are on fire"),
            flag("sleeping", "/sleeping", "1 while you sleep"),
            flag("alarm", "/alarm", "1 while the base alarm sounds"),
            flag("red_sky", "/red_sky", "1 while the sky is red"),
            flag("rain", "/rain", "1 while it rains"),
            flag("snow", "/snow", "1 while it snows")
        ],
        "events": [
            { "name": "damage", "path": "/hurt", "on": "increase",
              "description": "You were hurt; the value is the health lost, as a fraction of the maximum" },
            on("fire", "/burning", "You caught fire"),
            off("fire_out", "/burning", "The fire on you went out"),
            on("death", "/dead", "You died"),
            on("alarm", "/alarm", "The base alarm went off"),
            off("alarm_off", "/alarm", "The base alarm stopped"),
            on("red_sky", "/red_sky", "The sky turned red"),
            { "name": "lightning", "path": "/lightning", "on": "increase", "description": "Lightning struck" },
            on("rain", "/rain", "It started raining"),
            off("rain_stop", "/rain", "It stopped raining"),
            { "name": "hungry", "path": "/food", "on": "below", "threshold": 20, "cooldown_ms": 60000,
              "description": "Food dropped below 20%" },
            { "name": "tired", "path": "/sleep", "on": "below", "threshold": 20, "cooldown_ms": 60000,
              "description": "Rest dropped below 20%" },
            on("exhausted", "/exhausted", "You are exhausted"),
            { "name": "radiation", "path": "/radiation", "on": "increase", "cooldown_ms": 3000,
              "description": "You are taking radiation" },
            on("fell_asleep", "/sleeping", "You fell asleep"),
            off("woke_up", "/sleeping", "You woke up")
        ]
    })
}

fn elite() -> Value {
    let flag = |name: &str, description: &str| {
        json!({ "name": name, "description": description, "unit": "", "range": [0, 1] })
    };
    let event = |name: &str, description: &str| json!({ "name": name, "description": description });
    json!({
        "id": "elite",
        "name": "Elite Dangerous (Python script)",
        "type": "script",
        "description": "Elite Dangerous through the Status.json and journal files the game writes \
            for companion apps. The Python script in command follows them and sends Candela's line \
            protocol; it needs Python 3 (on Windows use \"python\" or \"py\" if \"python3\" is not \
            found). If the game's files are not in the usual folder (for example under Proton), set \
            ED_JOURNAL_DIR in env to that folder. To edit the script more easily, save it next to this \
            file and use [\"python3\", \"elite.py\"] as the command.",
        "enabled": true,
        "process": "EliteDangerous64.exe",
        "steam_app": 359320,
        "command": ["python3", "-u", "-c", ELITE_SCRIPT],
        "env": {},
        "signals": [
            flag("docked", "Docked at a station"),
            flag("landed", "Landed on a planet"),
            flag("gear", "Landing gear down"),
            flag("shields", "Shields up"),
            flag("supercruise", "In supercruise"),
            flag("hardpoints", "Hardpoints deployed"),
            flag("lights", "Ship lights on"),
            flag("scooping", "Scooping fuel"),
            flag("low_fuel", "Fuel below 25%"),
            flag("overheating", "Heat above 100%"),
            flag("in_danger", "In danger"),
            flag("interdicted", "Being interdicted"),
            { "name": "fuel", "description": "Fuel in the main tank", "unit": "t", "range": [0, 32] }
        ],
        "events": [
            event("kill", "You destroyed a ship (bounty or combat bond)"),
            event("died", "Your ship was destroyed"),
            event("hull_damage", "Hull damage; the value is the hull lost (0 to 1)"),
            event("under_attack", "You are under attack"),
            event("shields_down", "Your shields failed"),
            event("shields_up", "Your shields came back"),
            event("jump", "Hyperspace jump completed"),
            event("docked", "Docked"),
            event("interdicted", "You were interdicted"),
            event("heat_warning", "Heat warning")
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::def::{Kind, parse};

    #[test]
    fn valid_templates_for_every_type() {
        let list = templates();
        let mut kinds: Vec<&str> = list.iter().map(|t| t["type"].as_str().unwrap()).collect();
        kinds.sort();
        kinds.dedup();
        assert_eq!(kinds, vec!["file", "http_poll", "http_push", "pipboy", "script", "shared_memory", "tcp_json", "udp_binary", "udp_json"]);
        assert_eq!(list.len(), 8 + FILES.len(), "every file is valid JSON");
        let mut ids: Vec<&str> = list.iter().map(|t| t["id"].as_str().unwrap()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), list.len());
        for t in &list {
            let d = parse(t, None).unwrap_or_else(|e| panic!("{}: {e}", t["id"]));
            assert!(d.enabled);
            assert!(!t["description"].as_str().unwrap().is_empty());
            // Minecraft runs in Java (`javaw.exe`, `java`, whatever the launcher
            // starts), and its mod only pushes while the game runs. Path of Exile's
            // program has another name on Steam. Shared memory is only there while the
            // game runs, unless other programs make it too.
            let known = d.process.is_some() || ["minecraft", "path_of_exile", "path_of_exile2"].contains(&d.id.as_str()) || matches!(t["map"].as_str(), Some("$R3E")) || t["maps"][0]["map"] == "$pcars2$";
            assert!(known, "{}: examples only run with their game", d.id);
            assert!(!d.rules.signals.is_empty() && !d.rules.events.is_empty());
            assert!(d.rules.signals.iter().all(|s| !s.description.is_empty()), "{}", d.id);
            assert!(d.rules.events.iter().any(|e| !e.description.is_empty()));
        }
    }

    #[test]
    fn the_cs2_description_holds_the_cfg_file() {
        let t = cs2();
        let desc = t["description"].as_str().unwrap();
        assert!(desc.contains("gamestate_integration_candela.cfg"));
        assert!(desc.contains("\"uri\" \"http://127.0.0.1:7733/api/adapters/cs2/push\""));
        assert!(desc.contains("\"token\" \"TOKEN\"") && desc.contains("in place of TOKEN"));
        assert!(t.get("token").is_none(), "each adapter gets a random token");
        assert_eq!(parse(&t, None).unwrap().kind, Kind::HttpPush);
        // The cfg is balanced (Valve KeyValues braces).
        assert_eq!(CS2_CFG.matches('{').count(), CS2_CFG.matches('}').count());
    }

    #[test]
    fn the_dota_2_description_holds_the_cfg_file() {
        let t = templates().into_iter().find(|t| t["id"] == "dota2").unwrap();
        let desc = t["description"].as_str().unwrap();
        assert!(desc.contains("gamestate_integration_candela.cfg"));
        assert!(desc.contains("\"uri\" \"http://127.0.0.1:7733/api/adapters/dota2/push\""));
        assert!(desc.contains("\"token\" \"TOKEN\"") && desc.contains("in place of TOKEN"));
        assert!(t.get("token").is_none(), "each adapter gets a random token");
        assert_eq!(t["steam_app"], 570);
        assert_eq!(parse(&t, None).unwrap().kind, Kind::HttpPush);
    }

    #[test]
    fn the_dcs_description_holds_the_export_script() {
        let desc = dcs()["description"].as_str().unwrap().to_string();
        assert!(desc.contains("Export.lua"));
        assert!(desc.contains("setpeername(\"127.0.0.1\", 4123)"));
        assert_eq!(dcs()["bind"], "127.0.0.1:4123");
    }

    #[test]
    fn the_forza_layout_is_the_horizon_data_out_format() {
        let t = forza();
        let d = parse(&t, None).unwrap();
        let crate::def::Transport::UdpBinary { packets, bind } = &d.transport else {
            panic!("not udp_binary");
        };
        let crate::binary::Packet { layout, lengths, magic, .. } = &packets[0];
        assert_eq!(lengths, &[324]);
        assert!(magic.is_empty() && bind.ip().is_loopback());
        let at = |name: &str| layout.iter().find(|f| f.name == name).unwrap().offset;
        // Sled values as Turn 10 documents them, Dash values 12 bytes later.
        assert_eq!((at("race_on"), at("rpm"), at("slip_rear_right")), (0, 16, 192));
        assert_eq!((at("speed"), at("fuel"), at("lap"), at("gear"), at("steer")), (256, 288, 312, 319, 320));
        assert!(layout.iter().all(|f| f.offset + f.ty.size() <= 324));
        assert_eq!(d.rules.signals.len(), layout.len(), "every value is a signal");
    }

    #[test]
    fn the_votv_description_holds_the_mod() {
        let t = votv();
        let desc = t["description"].as_str().unwrap();
        assert!(desc.contains("Mods\\CandelaTelemetry\\Scripts\\main.lua") && desc.contains("enabled.txt"));
        assert!(desc.ends_with(VOTV_MOD_LUA));
        // The mod writes where the adapter reads.
        assert!(VOTV_MOD_LUA.contains(r#"os.getenv("TEMP")"#) && VOTV_MOD_LUA.contains(r#""\\candela-votv.jsonl""#));
        assert_eq!(t["path"], "%TEMP%\\candela-votv.jsonl");
        // Every value a rule reads is one the mod writes.
        let d = parse(&t, None).unwrap();
        let paths = d.rules.signals.iter().filter_map(|s| s.path.clone()).chain(d.rules.events.iter().filter_map(|e| e.path.clone()));
        for p in paths.chain(["/world".to_string(), "/detail".to_string()]) {
            let key = format!("put(\"{}\"", &p[1..]);
            assert!(VOTV_MOD_LUA.contains(&key) || p == "/world", "{p} is not written by the mod");
        }
        assert!(d.rules.records, "lines are records");
    }

    #[test]
    fn the_journal_example_follows_the_newest_journal() {
        let t = elite_journal();
        let d = parse(&t, None).unwrap();
        assert!(matches!(&d.transport, crate::def::Transport::File { paths, .. } if paths[0].ends_with("Journal.*.log")));
        assert!(d.rules.records, "journal lines are records");
    }

    #[test]
    fn the_script_example_runs_python() {
        let t = elite();
        assert_eq!(t["command"][0], "python3");
        assert_eq!(t["command"][3], ELITE_SCRIPT);
    }
}
