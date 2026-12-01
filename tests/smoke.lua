-- Smoke test: runs the addon outside the game against stand-in WoW functions
-- and checks what it saves. Run from the repo root:  lua tests/smoke.lua
-- (Lua 5.1+). Not shipped in the addon zip (see .pkgmeta).

local handler
local frame = setmetatable({}, { __index = function(_, k)
    if k == "SetScript" then return function(_, _, fn) handler = fn end end
    return function() end
end })
CreateFrame = function() return frame end
SlashCmdList = {}
local printed = {}
print = function(s) printed[#printed + 1] = s end
time = os.time  -- the game provides time() and date() like standard Lua

-- an invented character (the repo is public)
UnitName = function() return "Thrak" end
GetPlayerSurname = nil
C_PlayerInfo = { GetSurname = function() return "Ironhide" end }
UnitClass = function() return "Warrior", "WARRIOR" end
UnitRace = function() return "Orc", "Orc" end
UnitFactionGroup = function() return "Horde" end
UnitLevel = function() return 36 end
UnitXP = function() return 100 end
UnitXPMax = function() return 1000 end
GetXPExhaustion = function() return 250 end
GetMoney = function() return 123456 end
UnitPVPRank = function() error("missing API") end  -- a failing API must not break anything
local durability = { [1] = { 50, 50 }, [5] = { 20, 80 }, [7] = { 30, 60 }, [8] = { 44, 50 }, [16] = { 10, 100 } }
GetInventoryItemDurability = function(slot) local d = durability[slot]; if d then return d[1], d[2] end end
GetInventoryItemID = function(_, slot) return 1000 + slot end
GetInventoryItemLink = function(_, slot) return "item:" .. (1000 + slot) end
GetItemInfo = function(x) return "Item " .. tostring(x), x, 3 end
GetInventoryItemTexture = function(_, slot) return (slot == 16) and "Interface\\Icons\\x" or 130000 + slot end

dofile("LEDForeverSync.lua")
handler(frame, "PLAYER_ENTERING_WORLD")
SlashCmdList.LEDFOREVERSYNC("")  -- C_Timer is absent, so the event saved at once; /lfs saves again

local function check(cond, msg) if not cond then error("FAIL: " .. msg, 2) end end
local rec = LEDForeverSyncDB.characters["Thrak Ironhide"]
check(rec, "record saved under the full name")
check(rec.name == "Thrak" and rec.surname == "Ironhide", "name split")
check(rec.level == 36 and rec.xp == 100 and rec.xp_max == 1000 and rec.rested == 250, "level and XP")
check(rec.money == 123456 and rec.class == "warrior" and rec.faction == "horde", "gold, class, faction")
check(rec.rank == nil or rec.rank == 0, "a failing API leaves its field empty")
check(rec.durability == 10, "lowest durability %")
check(#rec.worn == 4, "four most worn items")
check(rec.worn[1].slot == "Main hand" and rec.worn[1].icon == nil, "a texture path is not an icon number")
check(rec.worn[2].slot == "Chest" and rec.worn[2].icon == 130005, "icon file number saved")
check(LEDForeverSyncDB.debug == nil, "no diagnostics saved")
check(printed[#printed]:find("level 36"), "/lfs prints the record")
print = io.write
print("smoke test passed\n")
