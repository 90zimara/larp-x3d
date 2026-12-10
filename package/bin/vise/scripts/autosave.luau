-- autosave.luau  --  VISE script for larp-dilih (game build 1.0.2.1)
-- Saves the game every 5 minutes (MISC::_REQUEST_SCRIPT_SAVE), the first save 2 minutes after loading.
-- If the game refuses (a menu, a mission moment) or a save is already running, it tries again 20 s later.
-- Real time: it counts while the game is paused. No hotkeys.
--
-- Shipped in bin\vise\scripts\ (larp-dilih 1.3); VISE runs it once VISE is installed and on
-- (launcher: VISE mods On, then the VISE button). Delete this file to turn autosave off.
-- MISC::_REQUEST_AUTO_SAVE is not used: in testing it only queued the request and then dropped it.

local CFG = {
    interval_s = 300,    -- 5 minutes
    first_delay_s = 120, -- wait this long after load before the first save
    retry_s = 20,        -- if the game refuses (returns false) or a save is running, retry after this long
}

local SAVE_NATIVE = "MISC::_REQUEST_SCRIPT_SAVE"
local BUSY_NATIVES = {
    "MISC::_IS_SAVE_IN_PROGRESS",
    "MISC::_IS_AUTO_SAVE_PENDING",
    "MISC::_IS_AUTOSAVE_QUEUED",
}

if not vise.native.available() then
    vise.log("autosave: natives unavailable; idle")
    return
end

local ticks = 0
local next_save = nil
local errors = 0

local function query(name)
    local ok, res = pcall(vise.native.call, name, "->b")
    if not ok then
        return nil
    end
    return res == true or (type(res) == "number" and res ~= 0)
end

local function busy()
    for _, name in ipairs(BUSY_NATIVES) do
        if query(name) == true then
            return true
        end
    end
    return false
end

-- Real seconds. VISE runs on_tick from its own steady-clock thread at tick_hz (vise.ini, 60),
-- and it keeps ticking while the game is paused, so this counts wall-clock time.
-- (v1 used MISC::GET_GAME_TIMER, which stops during pauses/menus, so saves came far too rarely.)
local TICK_HZ = 60 -- keep in step with tick_hz in vise.ini
local function now()
    return ticks / TICK_HZ
end

-- Returns true if the game accepted the save request.
local function save(reason)
    if busy() then
        vise.log("autosave: skipped (" .. reason .. "), a save is already running or queued")
        return false
    end

    local ok, res = pcall(vise.native.call, SAVE_NATIVE, "->b")
    if not ok then
        errors += 1
        vise.log("autosave: " .. SAVE_NATIVE .. " failed: " .. tostring(res))
        return false
    end

    if res == true or (type(res) == "number" and res ~= 0) then
        vise.log("autosave: save requested (" .. reason .. ")")
        return true
    end

    vise.log("autosave: game refused the save (" .. reason .. "), will retry")
    return false
end

vise.on_tick(function()
    ticks += 1

    if next_save == nil then
        next_save = now() + CFG.first_delay_s
    end

    if errors >= 3 then
        return -- the native keeps erroring; stop instead of spamming the log
    end

    -- Check the clock about once a second instead of every tick.
    if ticks % 60 == 0 and now() >= next_save then
        if save("timer") then
            next_save = now() + CFG.interval_s
        else
            next_save = now() + CFG.retry_s
        end
    end
end)

vise.log(string.format("autosave v2 loaded: every %d s real time (first in %d s)", CFG.interval_s, CFG.first_delay_s))
