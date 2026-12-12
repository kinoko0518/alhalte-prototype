-- Official Jargon: Aozora Bunko simple markup (aozora)
-- Supports:
--   《《text》》        -> Boten({ Text(text) })
--   ｜base《ruby》      -> Ruby(ruby, { Text(base) })
--   <kanji_run>《ruby》 -> Ruby(ruby, { Text(kanji_run) })

local ok_g, generast = pcall(require, "generast")
if not ok_g then
	generast = require("../../../../../jargon/lib/generast")
end

local aozora = {
	name = "aozora",
	label = "青空文庫記法",
	description = "ルビ (｜漢字《かんじ》 / 漢字《かんじ》) と傍点 (《《強調》》)",
	icon = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><style>svg{color:#44474e}@media(prefers-color-scheme:dark){svg{color:#c4c6d0}}</style><path d="M4 5.5A2.5 2.5 0 0 1 6.5 3H12v17H6.5A2.5 2.5 0 0 0 4 22V5.5Z"/><path d="M20 5.5A2.5 2.5 0 0 0 17.5 3H12v17h5.5a2.5 2.5 0 0 1 2.5 2V5.5Z"/><path d="M7.5 7.5h2M14.5 7.5h2"/></svg>',
}

local OPEN_DBL = "《《"
local CLOSE_DBL = "》》"
local OPEN_SGL = "《"
local CLOSE_SGL = "》"
local BAR = "｜"

local function is_kanji(cp)
	return (cp >= 0x4E00 and cp <= 0x9FFF) -- CJK Unified Ideographs
		or (cp >= 0x3400 and cp <= 0x4DBF) -- CJK Extension A
		or (cp >= 0xF900 and cp <= 0xFAFF) -- CJK Compatibility Ideographs
		or (cp >= 0x20000 and cp <= 0x2CEAF) -- CJK Extension B..E
		or cp == 0x3005 -- 々
		or cp == 0x3006 -- 〆
		or cp == 0x3007 -- 〇
		or cp == 0x30F6 -- ヶ
end

-- Split trailing Kanji run from a UTF-8 plain text string.
-- Returns (prefix, kanji_run) if trailing Kanji run is non-empty, else (str, nil).
local function split_trailing_kanji(str)
	if str == "" then
		return str, nil
	end
	local positions = {}
	local codes = {}
	for p, cp in utf8.codes(str) do
		table.insert(positions, p)
		table.insert(codes, cp)
	end
	local split_idx = #codes + 1
	for i = #codes, 1, -1 do
		if is_kanji(codes[i]) then
			split_idx = i
		else
			break
		end
	end
	if split_idx > #codes then
		return str, nil
	end
	local byte_pos = positions[split_idx]
	return string.sub(str, 1, byte_pos - 1), string.sub(str, byte_pos)
end

local function parse_aozora_text(text)
	local len = #text
	local pos = 1
	local plain_buf = {}
	local nodes = {}
	local changed = false

	local function flush_plain()
		if #plain_buf > 0 then
			local s = table.concat(plain_buf)
			plain_buf = {}
			if s ~= "" then
				table.insert(nodes, generast.Text(s))
			end
		end
	end

	while pos <= len do
		if string.sub(text, pos, pos + #OPEN_DBL - 1) == OPEN_DBL then
			local close_pos = string.find(text, CLOSE_DBL, pos + #OPEN_DBL, true)
			if close_pos ~= nil then
				flush_plain()
				local inner = string.sub(text, pos + #OPEN_DBL, close_pos - 1)
				table.insert(nodes, generast.Boten({ generast.Text(inner) }))
				pos = close_pos + #CLOSE_DBL
				changed = true
				continue
			end
		elseif string.sub(text, pos, pos + #BAR - 1) == BAR then
			local open_pos = string.find(text, OPEN_SGL, pos + #BAR, true)
			if open_pos ~= nil then
				local close_pos = string.find(text, CLOSE_SGL, open_pos + #OPEN_SGL, true)
				local between = string.sub(text, pos + #BAR, open_pos - 1)
				if
					close_pos ~= nil
					and string.find(between, "\n", 1, true) == nil
					and string.find(between, BAR, 1, true) == nil
					and string.sub(text, open_pos, open_pos + #OPEN_DBL - 1) ~= OPEN_DBL
				then
					local ruby = string.sub(text, open_pos + #OPEN_SGL, close_pos - 1)
					if string.find(ruby, "\n", 1, true) == nil and ruby ~= "" then
						flush_plain()
						table.insert(nodes, generast.Ruby(ruby, { generast.Text(between) }))
						pos = close_pos + #CLOSE_SGL
						changed = true
						continue
					end
				end
			end
		elseif string.sub(text, pos, pos + #OPEN_SGL - 1) == OPEN_SGL then
			local close_pos = string.find(text, CLOSE_SGL, pos + #OPEN_SGL, true)
			if close_pos ~= nil then
				local ruby = string.sub(text, pos + #OPEN_SGL, close_pos - 1)
				if
					ruby ~= ""
					and string.find(ruby, "\n", 1, true) == nil
					and string.find(ruby, OPEN_SGL, 1, true) == nil
				then
					local current_plain = table.concat(plain_buf)
					local prefix, kanji = split_trailing_kanji(current_plain)
					if kanji ~= nil then
						plain_buf = {}
						if prefix ~= "" then
							table.insert(nodes, generast.Text(prefix))
						end
						table.insert(nodes, generast.Ruby(ruby, { generast.Text(kanji) }))
						pos = close_pos + #CLOSE_SGL
						changed = true
						continue
					end
				end
			end
		end

		-- Advance by one UTF-8 character (or 1 byte if invalid)
		local b = string.byte(text, pos)
		local char_len = 1
		if b >= 0xF0 then
			char_len = 4
		elseif b >= 0xE0 then
			char_len = 3
		elseif b >= 0xC0 then
			char_len = 2
		end
		local next_pos = math.min(len + 1, pos + char_len)
		table.insert(plain_buf, string.sub(text, pos, next_pos - 1))
		pos = next_pos
	end

	if not changed then
		return nil
	end
	flush_plain()
	return nodes
end

function aozora.declare(_input)
	return {}
end

function aozora.run(ast, _ctx)
	return generast.walk(ast, function(text)
		return parse_aozora_text(text)
	end)
end

return aozora
