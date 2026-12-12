-- Official Jargon: Frozen imported dice roll (frozen_roll)
-- Syntax: {{roll|<escaped_cmd>|<escaped_result>|<kind>[,secret]}}

local ok_g, generast = pcall(require, "generast")
if not ok_g then
	generast = require("../../../../../jargon/lib/generast")
end

local frozen_roll = {
	name = "frozen_roll",
	label = "移管ダイスログ（凍結表示）",
	description = "外部ログ取り込み時の固定ダイス結果 ({{roll|...}}) を Freeze 表示",
	icon = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><style>svg{color:#44474e}@media(prefers-color-scheme:dark){svg{color:#c4c6d0}}</style><path d="M12 2v20M4.93 6.5l14.14 11M19.07 6.5L4.93 17.5"/><path d="M9.5 4.5L12 7l2.5-2.5M9.5 19.5L12 17l2.5 2.5"/></svg>',
}

local COLORS = {
	critical = 0x1565c0ff,
	fumble = 0xb71c1cff,
	success = 0x2e7d32ff,
	failure = 0xc62828ff,
}

local function unescape_field(s)
	local out = {}
	local i = 1
	local len = #s
	while i <= len do
		local ch = string.sub(s, i, i)
		if ch == "\\" and i < len then
			local nxt = string.sub(s, i + 1, i + 1)
			if nxt == "n" then
				table.insert(out, "\n")
			elseif nxt == "r" then
				table.insert(out, "\r")
			elseif nxt == "|" or nxt == "\\" or nxt == "}" then
				table.insert(out, nxt)
			else
				table.insert(out, ch)
				table.insert(out, nxt)
			end
			i = i + 2
		else
			table.insert(out, ch)
			i = i + 1
		end
	end
	return table.concat(out)
end

-- Find closing `}}` starting from `pos`, respecting `\` escapes.
local function find_marker_end(s, pos)
	local i = pos
	local len = #s
	while i < len do
		local ch = string.sub(s, i, i)
		if ch == "\\" then
			i = i + 2
		elseif ch == "}" and string.sub(s, i + 1, i + 1) == "}" then
			return i
		else
			i = i + 1
		end
	end
	return nil
end

-- Split payload on unescaped `|` characters.
local function split_fields(s)
	local fields = {}
	local cur = {}
	local i = 1
	local len = #s
	while i <= len do
		local ch = string.sub(s, i, i)
		if ch == "\\" and i < len then
			table.insert(cur, ch)
			table.insert(cur, string.sub(s, i + 1, i + 1))
			i = i + 2
		elseif ch == "|" then
			table.insert(fields, table.concat(cur))
			cur = {}
			i = i + 1
		else
			table.insert(cur, ch)
			i = i + 1
		end
	end
	table.insert(fields, table.concat(cur))
	return fields
end

local function parse_flags(raw)
	local kind = "normal"
	local secret = false
	for token in string.gmatch(raw or "", "[^,]+") do
		if token == "secret" then
			secret = true
		elseif token ~= "" then
			kind = token
		end
	end
	return kind, secret
end

local function build_frozen_node(cmd, result, flags_raw)
	local kind, secret = parse_flags(flags_raw)
	local color = COLORS[kind]
	local inner = {}

	if secret then
		table.insert(inner, generast.Pill(0x787878ff, { generast.Text("シークレット") }))
		table.insert(inner, generast.Text(" "))
	end

	if cmd ~= "" and result ~= "" then
		table.insert(inner, generast.Text(cmd .. "\n"))
		if color ~= nil then
			table.insert(inner, generast.TextColor(color, { generast.Text(result) }))
		else
			table.insert(inner, generast.Text(result))
		end
	elseif result ~= "" then
		if color ~= nil then
			table.insert(inner, generast.TextColor(color, { generast.Text(result) }))
		else
			table.insert(inner, generast.Text(result))
		end
	elseif cmd ~= "" then
		table.insert(inner, generast.Text(cmd))
	end

	return generast.Freeze(inner)
end

function frozen_roll.declare(_input)
	return {}
end

function frozen_roll.run(ast, _ctx)
	return generast.walk(ast, function(text)
		if string.find(text, "{{roll|", 1, true) == nil then
			return nil
		end

		local out = {}
		local pos = 1
		local len = #text
		local matched = false

		while pos <= len do
			local start_idx = string.find(text, "{{roll|", pos, true)
			if start_idx == nil then
				if pos <= len then
					table.insert(out, generast.Text(string.sub(text, pos)))
				end
				break
			end

			if start_idx > pos then
				table.insert(out, generast.Text(string.sub(text, pos, start_idx - 1)))
			end

			local body_start = start_idx + 7
			local end_idx = find_marker_end(text, body_start)
			if end_idx == nil then
				table.insert(out, generast.Text(string.sub(text, start_idx)))
				break
			end

			local body = string.sub(text, body_start, end_idx - 1)
			local fields = split_fields(body)
			if #fields >= 2 then
				matched = true
				local cmd = unescape_field(fields[1] or "")
				local result = unescape_field(fields[2] or "")
				local flags = unescape_field(fields[3] or "normal")
				table.insert(out, build_frozen_node(cmd, result, flags))
			else
				table.insert(out, generast.Text(string.sub(text, start_idx, end_idx + 1)))
			end

			pos = end_idx + 2
		end

		if not matched then
			return nil
		end
		return out
	end)
end

return frozen_roll
