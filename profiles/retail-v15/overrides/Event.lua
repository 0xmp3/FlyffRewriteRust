-- Retail V15 event schedule (FlyffRewriteRust `custom` profile).
--
-- The VS22 repack Resource ships a permanent "Level Up Rewards!" event (2000-2099):
-- EXP x20, item and piece drop x10, gold x250, and level-up gifts (a Lawolf pet box at
-- level 2 and arrows at level 15 for every class). Retail V15 had no permanent event;
-- its Event.lua held only dated events that had long expired, so every factor was 1.0.
-- This file shadows Resource/Event.lua with that retail state. To run a real event, add an
-- AddEvent block with a SetTime window (see LuaFunc/EventFunc.lua for the setters).

dofile(".\\LuaFunc\\EventFunc.lua")

bNotice = false		-- automatic notice off
Notice( "Tue 08:44", 5, 10 )	-- notice time, interval (min), repeat count
	AddMessage( "" )

-- expected concurrent users per hour (used by the hourly event spawns)
tHour = { 505, 409, 324, 280, 220, 203, 202, 212,
	  227, 261, 302, 349, 571, 701, 764, 803,
	  790, 789, 754, 849, 936, 940, 919, 720 }
