-- LED Forever Sync
-- Saves each character's progress into SavedVariables so the LEDMatrix
-- "WoW: Forever Characters" plugin can show it on an LED matrix. The game
-- writes SavedVariables on logout and /reload; the LEDForeverSync desktop app
-- (app/ in this repo) picks the file up from there and sends it to the display.
--
-- For reviewers: WoW addons cannot open network connections or touch files;
-- the only output of this addon is the LEDForeverSyncDB table, which the game
-- itself saves to WTF/Account/<account>/SavedVariables/LEDForeverSync.lua.
-- What is saved is listed in the README ("Saved per character"). The addon
-- adds no UI beyond the /lfs command.
--
-- Every game API call is wrapped in pcall (see try): WoW: Forever's client
-- (interface 16001) mixes Classic and modern APIs, so whichever of a pair
-- exists is used and a missing one is simply skipped, never an error.

local VERSION = 1  -- format of LEDForeverSyncDB; bump if a field changes meaning

LEDForeverSyncDB = LEDForeverSyncDB or {}
LEDForeverSyncDB.debug = nil  -- older builds saved name diagnostics here; no longer kept

-- Call fn safely: its results, or nil if fn doesn't exist or raised an error.

local function try(fn, ...)
    if type(fn) ~= "function" then return nil end
    local ok, a, b, c, d, e, f, g, h, i, j, k, l = pcall(fn, ...)
    if ok then return a, b, c, d, e, f, g, h, i, j, k, l end
    return nil
end

-- tbl[name] if tbl is a table, else nil (API results are sometimes nil).
local function field(tbl, name)
    if type(tbl) == "table" then return tbl[name] end
    return nil
end

-- Seconds since 1970, from the server clock when available.
local function now()
    return try(GetServerTime) or time()
end

-- Race file names that differ from the plugin's race keys.
local RACE_FILES = { Scourge = "undead", NightElf = "nightelf", BloodElf = "bloodelf" }

-- v if it's a positive number, else nil (the game reports 0 for "not loaded yet").
local function positive(v)
    if type(v) == "number" and v > 0 then return v end
    return nil
end

-- What each name API returned on the last lookup, for "/lfs debug". Kept in
-- memory only: it is never saved.
local nameCandidates = {}

-- WoW: Forever's UnitName returns only the first name; try the other name
-- APIs for one that carries the surname ("Thrak Ironhide").
local function fullName()
    local candidates = {}
    local function add(label, v)
        if type(v) == "string" and v ~= "" then candidates[#candidates + 1] = label .. "=" .. v end
        return v
    end
    local first = add("UnitName", try(UnitName, "player"))
    local best
    for _, pair in ipairs({
        { "GetUnitName", function() return GetUnitName("player", true) end },
        { "UnitFullName", function() return UnitFullName("player") end },
        { "UnitNameUnmodified", function() return UnitNameUnmodified("player") end },
        { "UnitPVPName", function() return UnitPVPName("player") end },
        { "C_PlayerInfo.GetPlayerFullName", function()
            local loc = PlayerLocation and PlayerLocation:CreateFromUnit("player")
            return loc and C_PlayerInfo and C_PlayerInfo.GetName and C_PlayerInfo.GetName(loc)
        end },
        { "GetPlayerSurname", function() return C_PlayerInfo and C_PlayerInfo.GetSurname and C_PlayerInfo.GetSurname() end },
    }) do
        local v = add(pair[1], try(pair[2]))
        -- a name with a space that starts with the first name (UnitPVPName may carry a title)
        if not best and type(v) == "string" and first
                and v:find("^" .. first:gsub("%p", "%%%0") .. " %S") then  -- first name, escaped for the pattern
            best = v
        end
        if not best and pair[1] == "GetPlayerSurname" and type(v) == "string" and v ~= "" and first then
            best = first .. " " .. v
        end
    end
    nameCandidates = candidates
    return best or first
end

-- "Thrak Ironhide" -> "Thrak", "Ironhide".
local function splitName(full)
    if not full then return "", "" end
    local first, rest = full:match("^(%S+)%s+(.+)$")
    if first then return first, rest end
    return full, ""
end

-- ---------------------------------------------------------------------
-- the record for the current character
-- ---------------------------------------------------------------------

-- The inbox is only readable at a mailbox: remember what it showed this session.
local mailCache = { count = nil, expires_at = nil, checked_at = nil }

-- Count the mail and find when the first item expires (called when the inbox updates).
local function scanMail()
    local count = try(GetInboxNumItems)
    if not count then return end
    local soonest
    for i = 1, count do
        local _, _, _, _, _, _, daysLeft = try(GetInboxHeaderInfo, i)
        if daysLeft and (not soonest or daysLeft < soonest) then soonest = daysLeft end
    end
    local t = now()
    mailCache.count = count
    mailCache.expires_at = soonest and math.floor(t + soonest * 86400) or nil
    mailCache.checked_at = t
end

-- Current honor points, from whichever API this client has.
local function honor()
    local info = try(C_CurrencyInfo and C_CurrencyInfo.GetCurrencyInfo, 1792)
    if field(info, "quantity") then return info.quantity end
    local h = try(GetHonorCurrency)
    if h then return h end
    return try(UnitHonor, "player")
end

-- PvP rank number (0-14) and progress toward the next rank (0-1).
local function pvpRank()
    local id = try(UnitPVPRank, "player")
    if not id or id == 0 then return 0, nil end
    local _, number = try(GetPVPRankInfo, id)
    return number or math.max(0, id - 4), try(GetPVPRankProgress)
end

-- Every faction with a standing (name, tier 0-7, progress in the tier) and the watched one.
local function reputations()
    local reps, watched = {}, nil
    local n = try(C_Reputation and C_Reputation.GetNumFactions) or try(GetNumFactions) or 0
    for i = 1, math.min(n, 200) do
        local data = try(C_Reputation and C_Reputation.GetFactionDataByIndex, i)
        if data then
            if not data.isHeader or data.isHeaderWithRep then
                local lo, hi = data.currentReactionThreshold or 0, data.nextReactionThreshold or 0
                reps[#reps + 1] = { name = data.name, standing = (data.reaction or 4) - 1,
                                    value = (data.currentStanding or 0) - lo, max = hi - lo }
                if data.isWatched then watched = data.name end
            end
        else
            local name, _, standing, barMin, barMax, barValue, _, _, isHeader, _, hasRep, isWatched = try(GetFactionInfo, i)
            if name and (not isHeader or hasRep) then
                reps[#reps + 1] = { name = name, standing = (standing or 4) - 1,
                                    value = (barValue or 0) - (barMin or 0), max = (barMax or 0) - (barMin or 0) }
                if isWatched then watched = name end
            end
        end
    end
    local w = try(C_Reputation and C_Reputation.GetWatchedFactionData)
    if field(w, "name") then watched = w.name end
    if not watched then watched = try(GetWatchedFactionInfo) end
    return reps, watched
end

-- Professions with skill and cap, from the modern API or the Classic skill list.
local function professions()
    local out = {}
    local a, b, c, d, e = try(GetProfessions)
    if a or b or c or d or e then
        for slot, idx in pairs({ a, b, c, d, e }) do
            local name, _, level, maxLevel = try(GetProfessionInfo, idx)
            if name then out[#out + 1] = { name = name, skill = level, max = maxLevel, secondary = slot > 2 } end
        end
        return out
    end
    local section
    for i = 1, (try(GetNumSkillLines) or 0) do
        local name, isHeader, _, rank, _, _, maxRank = try(GetSkillLineInfo, i)
        if isHeader then
            section = name
        elseif name and (section == TRADE_SKILLS or section == "Professions" or section == "Secondary Skills"
                or section == SECONDARY_SKILLS) then
            out[#out + 1] = { name = name, skill = rank, max = maxRank,
                              secondary = (section == "Secondary Skills" or section == SECONDARY_SKILLS) }
        end
    end
    return out
end

local SLOT_NAMES = {
    [1] = "Head", [3] = "Shoulders", [5] = "Chest", [6] = "Waist", [7] = "Legs", [8] = "Feet",
    [9] = "Wrists", [10] = "Hands", [16] = "Main hand", [17] = "Off hand", [18] = "Ranged",
}
local QUALITY = { [0] = "poor", [1] = "common", [2] = "uncommon", [3] = "rare", [4] = "epic", [5] = "legendary" }

-- Lowest durability %, and the four most worn items. `icon` is the game's
-- icon file number: the display downloads that picture from Blizzard itself.
local function durability()
    local lowest
    local worn = {}
    for slot = 1, 19 do
        local cur, max = try(GetInventoryItemDurability, slot)
        if cur and max and max > 0 then
            local pct = cur / max
            if not lowest or pct < lowest then lowest = pct end
            local id = try(GetInventoryItemID, "player", slot)
            local link = try(GetInventoryItemLink, "player", slot)
            local itemName, _, quality = try(GetItemInfo, link or id)
            local icon = try(GetInventoryItemTexture, "player", slot)
            worn[#worn + 1] = {
                slot = SLOT_NAMES[slot] or ("Slot " .. slot), item_id = id, name = itemName,
                cur = cur, max = max, quality = quality and QUALITY[quality] or nil,
                icon = (type(icon) == "number") and icon or nil,
            }
        end
    end
    table.sort(worn, function(a, b)
        local pa, pb = a.cur / a.max, b.cur / b.max
        if pa ~= pb then return pa < pb end
        return a.slot < b.slot
    end)
    for i = #worn, 5, -1 do worn[i] = nil end
    return lowest and math.floor(lowest * 100 + 0.5) or nil, (#worn > 0) and worn or nil
end

-- Free and total bag slots.
local function bags()
    local free, total = 0, 0
    for bag = 0, 4 do
        local f = try(C_Container and C_Container.GetContainerNumFreeSlots, bag) or try(GetContainerNumFreeSlots, bag)
        local t = try(C_Container and C_Container.GetContainerNumSlots, bag) or try(GetContainerNumSlots, bag)
        free, total = free + (f or 0), total + (t or 0)
    end
    if total == 0 then return nil, nil end
    return free, total
end

-- Save the current character's record into LEDForeverSyncDB.characters["Name Surname"].
-- On logout only the logout time and rested state are updated (other APIs read 0 then).
local function snapshot(loggingOut)
    local full = fullName()
    if not full or full == UNKNOWNOBJECT then return end
    local name, surname = splitName(full)
    local _, classFile = try(UnitClass, "player")
    local _, raceFile = try(UnitRace, "player")
    local faction = try(UnitFactionGroup, "player")
    local level = try(UnitLevel, "player")
    local rank, progress = pvpRank()
    local hk = try(GetPVPLifetimeStats)
    local _, weekly = try(GetPVPThisWeekStats)
    local reps, watched = reputations()
    local free, total = bags()
    local _, equipped = try(GetAverageItemLevel)
    local lowestDurability, worn = durability()
    local t = now()

    local db = LEDForeverSyncDB
    db.version = VERSION
    db.characters = db.characters or {}
    local first = try(UnitName, "player")
    local old = db.characters[full] or (first and db.characters[first]) or {}
    if first and first ~= full then db.characters[first] = nil end  -- an older save keyed by first name only
    if loggingOut and next(old) then
        -- While logging out many APIs already read 0: keep the last in-game
        -- snapshot and only stamp the logout (rested XP grows from here).
        local t0 = now()
        old.logout_at = t0
        old.updated_at = t0
        old.resting = try(IsResting) and true or false
        old.rested = try(GetXPExhaustion) or old.rested
        db.characters[full] = old
        return
    end
    local rec = {
        name = name, surname = surname,
        faction = faction and faction:lower() or nil,
        race = raceFile and (RACE_FILES[raceFile] or raceFile:lower()) or nil,
        class = classFile and classFile:lower() or nil,
        ruleset = ((try(GetRealmName) or ""):lower() ~= "" and (try(GetRealmName) or ""):lower()) or nil,
        level = positive(level),
        xp = positive(try(UnitXPMax, "player")) and try(UnitXP, "player") or nil,
        xp_max = positive(try(UnitXPMax, "player")),
        rested = try(GetXPExhaustion) or 0,
        resting = try(IsResting) and true or false,
        money = try(GetMoney),
        guild = try(GetGuildInfo, "player"),
        zone = try(GetRealZoneText),
        honor = honor(), rank = rank, rank_progress = progress,
        honorable_kills = positive(hk), weekly_rank_points = weekly,
        reps = reps, watched_rep = watched,
        professions = (function() local p = professions(); return (#p > 0) and p or nil end)(),
        durability = lowestDurability, worn = worn,
        bags_free = free, bags_total = total,
        ilvl = positive(equipped) and math.floor(equipped + 0.5) or nil,
        updated_at = t,
        logout_at = loggingOut and t or old.logout_at,
    }
    -- Mail is only known once the mailbox has been opened this session; keep
    -- the last count otherwise, and refresh the unread flag every time.
    local count = mailCache.count
    if count == nil and old.mail then count = old.mail.count end
    rec.mail = {
        count = count or 0,
        unread = (try(HasNewMail) and true) or false,
        expires_at = mailCache.expires_at or (old.mail and old.mail.expires_at) or nil,
        checked_at = mailCache.checked_at or (old.mail and old.mail.checked_at) or nil,
    }
    -- a field the game didn't answer this time keeps its last known value
    for k, v in pairs(old) do
        if rec[k] == nil and k ~= "logout_at" then rec[k] = v end
    end
    db.characters[full] = rec
end

-- ---------------------------------------------------------------------
-- events and the slash command
-- ---------------------------------------------------------------------

local frame = CreateFrame("Frame")
local EVENTS = {
    "PLAYER_ENTERING_WORLD", "PLAYER_LEVEL_UP", "PLAYER_XP_UPDATE", "UPDATE_EXHAUSTION",
    "PLAYER_UPDATE_RESTING", "PLAYER_MONEY", "UPDATE_FACTION", "MAIL_INBOX_UPDATE", "UPDATE_PENDING_MAIL",
    "MAIL_CLOSED", "PLAYER_LOGOUT", "PLAYER_LEAVING_WORLD", "ZONE_CHANGED_NEW_AREA", "UPDATE_INVENTORY_DURABILITY",
}
for _, ev in ipairs(EVENTS) do pcall(frame.RegisterEvent, frame, ev) end

local pending = false
local function soon()
    -- Coalesce bursts of events into one snapshot a second later.
    if pending then return end
    pending = true
    local after = C_Timer and C_Timer.After
    if after then
        after(1, function() pending = false; pcall(snapshot, false) end)
    else
        pending = false
        pcall(snapshot, false)
    end
end

frame:SetScript("OnEvent", function(_, event)
    if event == "MAIL_INBOX_UPDATE" then
        pcall(scanMail)
        soon()
    elseif event == "PLAYER_LOGOUT" then
        pcall(snapshot, true)
    elseif event == "PLAYER_LEAVING_WORLD" then
        -- a loading screen (or the start of a logout): nothing reliable to read
    else
        soon()
    end
end)

-- /lfs: save now and print what was saved; "/lfs debug" also lists the name APIs.
SLASH_LEDFOREVERSYNC1 = "/lfs"
SLASH_LEDFOREVERSYNC2 = "/ledforever"
SlashCmdList.LEDFOREVERSYNC = function(msg)
    pcall(snapshot, false)
    if msg and msg:lower():find("debug") then
        print("|cffffc828LED Forever Sync|r name APIs: "
            .. (#nameCandidates > 0 and table.concat(nameCandidates, ", ") or "none"))
    end
    local full = fullName() or "?"
    local rec = LEDForeverSyncDB.characters and LEDForeverSyncDB.characters[full]
    if not rec then
        print("|cffffc828LED Forever Sync|r: nothing saved yet.")
        return
    end
    local restedPct = (rec.xp_max and rec.xp_max > 0) and math.floor((rec.rested or 0) / rec.xp_max * 100) or 0
    print(string.format("|cffffc828LED Forever Sync|r: %s, level %s, %d%% rested, %s mail. "
        .. "It reaches the LED matrix after you log out or /reload.",
        full, tostring(rec.level or "?"), restedPct, tostring(rec.mail and rec.mail.count or 0)))
end
