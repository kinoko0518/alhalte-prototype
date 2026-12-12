-- Official Jargon: Call of Cthulhu 6th Edition (coc6)

local ok_g, generast = pcall(require, "generast")
if not ok_g then
	generast = require("../../../../../jargon/lib/generast")
end

local ok_a, abcd = pcall(require, "abcd")
if not ok_a then
	abcd = require("../../../../../jargon/lib/abcd")
end

local coc6 = {
	name = "coc6",
	label = "クトゥルフ神話TRPG 第6版",
	description = "CoC6 判定 (CCB/CC/1D100<=目標値, SCCB シークレットダイス)",
	icon = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><style>svg{color:#44474e}@media(prefers-color-scheme:dark){svg{color:#c4c6d0}}</style><path d="M2 12s3.8-6 10-6 10 6 10 6-3.8 6-10 6-10-6-10-6Z"/><circle cx="12" cy="12" r="3"/><path d="M12 3v2M12 19v2M4.5 6.5l1.4 1.4M18.1 16.1l1.4 1.4M19.5 6.5l-1.4 1.4M5.9 16.1l-1.4 1.4"/></svg>',
}

local function trim(s)
	return (string.gsub(s, "^%s*(.-)%s*$", "%1"))
end

local function split_lines(s)
	local lines = {}
	local start = 1
	while true do
		local nl = string.find(s, "\n", start, true)
		if nl == nil then
			table.insert(lines, string.sub(s, start))
			break
		end
		table.insert(lines, string.sub(s, start, nl - 1))
		start = nl + 1
	end
	return lines
end

local function normalize_line(line)
	local s = trim(line)
	s = string.gsub(s, "＜＝", "<=")
	s = string.gsub(s, "＝", "=")
	s = string.gsub(s, "＜", "<")
	s = string.gsub(s, "＋", "+")
	s = string.gsub(s, "－", "-")
	s = string.gsub(s, "＊", "*")
	s = string.gsub(s, "／", "/")
	s = string.gsub(s, "（", "(")
	s = string.gsub(s, "）", ")")
	s = string.gsub(s, "｛", "{")
	s = string.gsub(s, "｝", "}")
	return s
end

-- Parse a single line for CoC6 command:
-- (S?)(CCB|CC|1D100)<=EXPR [【技能】 or skill]
local function parse_coc6_line(line)
	local s = normalize_line(line)
	local lower = string.lower(s)

	local secret = false
	local rest = s
	local rest_lower = lower
	if string.sub(rest_lower, 1, 1) == "s" then
		local after = string.sub(rest_lower, 2)
		if
			string.sub(after, 1, 3) == "ccb"
			or string.sub(after, 1, 2) == "cc"
			or string.sub(after, 1, 5) == "1d100"
		then
			secret = true
			rest = string.sub(rest, 2)
			rest_lower = after
		end
	end

	local cmd_kind = nil
	local cmd_len = 0
	if string.sub(rest_lower, 1, 3) == "ccb" then
		cmd_kind = "CCB"
		cmd_len = 3
	elseif string.sub(rest_lower, 1, 2) == "cc" then
		-- Reject CoC7 suffixes like CCB1, CCP, CC+1, CC-1
		local ch4 = string.sub(rest_lower, 3, 3)
		if ch4 == "p" or ch4 == "+" or ch4 == "-" then
			return nil
		end
		cmd_kind = "CC"
		cmd_len = 2
	elseif string.sub(rest_lower, 1, 5) == "1d100" then
		cmd_kind = "1D100"
		cmd_len = 5
	else
		return nil
	end

	-- Reject CoC7 CCB1/CCB2
	if cmd_kind == "CCB" then
		local ch4 = string.sub(rest_lower, 4, 4)
		if ch4 >= "0" and ch4 <= "9" then
			return nil
		end
	end

	local after_cmd = trim(string.sub(rest, cmd_len + 1))
	if string.sub(after_cmd, 1, 2) ~= "<=" then
		return nil
	end

	local rhs = trim(string.sub(after_cmd, 3))
	if rhs == "" then
		return nil
	end

	-- Extract optional 【技能】 or trailing comment after whitespace
	local target_expr = rhs
	local skill = nil

	local bracket_start = string.find(rhs, "【", 1, true)
	if bracket_start ~= nil then
		target_expr = trim(string.sub(rhs, 1, bracket_start - 1))
		local bracket_end = string.find(rhs, "】", bracket_start + 3, true)
		if bracket_end ~= nil then
			skill = string.sub(rhs, bracket_start + 3, bracket_end - 1)
		else
			skill = trim(string.sub(rhs, bracket_start))
		end
	else
		local sp = string.find(rhs, "%s+")
		if sp ~= nil then
			target_expr = trim(string.sub(rhs, 1, sp - 1))
			skill = trim(string.sub(rhs, sp + 1))
			if skill == "" then
				skill = nil
			end
		end
	end

	local ok_parse, target_ast = pcall(abcd.parse, target_expr)
	if not ok_parse or abcd.has_dice(target_ast) then
		return nil
	end

	return {
		secret = secret,
		cmd = cmd_kind,
		is_ccb = (cmd_kind == "CCB" or cmd_kind == "1D100"),
		target_ast = target_ast,
		skill = skill,
	}
end

local function judge_coc6(r, target, is_ccb)
	local crit_max = if is_ccb then 5 else 1
	local fumble_min = if is_ccb then 96 else 100
	local special_max = math.floor(target / 5)

	if r == 100 then
		return "致命的失敗", 0xb71c1cff
	elseif r <= target then
		if r <= crit_max then
			return "決定的成功", 0x1565c0ff
		elseif r <= special_max then
			return "スペシャル", 0x00838fff
		else
			return "成功", 0x2e7d32ff
		end
	else
		if r >= fumble_min then
			return "致命的失敗", 0xb71c1cff
		else
			return "失敗", 0xc62828ff
		end
	end
end

function coc6.declare(input)
	local text = if type(input) == "string" then input else generast.to_plain_text(input)
	for _, line in ipairs(split_lines(text)) do
		if parse_coc6_line(line) ~= nil then
			return { "me.status.*", "me.parameter.*", "me.secret.pepper" }
		end
	end
	return {}
end

function coc6.run(ast, ctx)
	local fn_read = (ctx and ctx.read) or read
	local fn_attribute = (ctx and ctx.attribute) or attribute
	local fn_random = (ctx and ctx.random) or random or math.random
	local resolver = abcd.from_read(fn_read)

	return generast.walk(ast, function(text)
		local lines = split_lines(text)
		local any_matched = false
		local out_nodes = {}

		for idx, line in ipairs(lines) do
			if idx > 1 then
				table.insert(out_nodes, generast.Text("\n"))
			end
			local parsed = parse_coc6_line(line)
			if parsed == nil then
				table.insert(out_nodes, generast.Text(line))
			else
				local ok_target, target_val = pcall(abcd.eval, parsed.target_ast, resolver)
				local target_denied = not ok_target
					and string.find(tostring(target_val), "denied reference", 1, true) ~= nil
				if not ok_target and not target_denied then
					table.insert(out_nodes, generast.Text(line))
				else
					any_matched = true
					if type(fn_attribute) == "function" then
						fn_attribute("staging.diceroll", "diceroll")
					end

					local salt = nil
					local denied = target_denied
					if parsed.secret and not denied then
						if type(fn_read) == "function" then
							local pepper, status = fn_read("me.secret.pepper")
							if status == "denied" then
								denied = true
							elseif status == "ok" and pepper ~= nil then
								salt = tostring(pepper)
							end
						end
					end

					if denied then
						local pill_text = if parsed.secret then "シークレットダイス" else "ステータス非公開"
						table.insert(
							out_nodes,
							generast.Freeze({
								generast.Pill(0x787878ff, { generast.Text(pill_text) }),
							})
						)
					else
						local target = math.floor(target_val)
						local r = if salt ~= nil then fn_random(1, 100, salt) else fn_random(1, 100)
						local judgement, color = judge_coc6(r, target, parsed.is_ccb)
						local skill_part = if parsed.skill ~= nil then " 【" .. parsed.skill .. "】" else ""
						local cmd_str = parsed.cmd .. "<=" .. tostring(target) .. skill_part

						local inner = {}
						if parsed.secret then
							table.insert(inner, generast.Pill(0x787878ff, { generast.Text("シークレット") }))
							table.insert(inner, generast.Text(" "))
						end
						table.insert(inner, generast.Text(cmd_str .. " ＞ " .. tostring(r) .. " ＞ "))
						table.insert(inner, generast.TextColor(color, { generast.Text(judgement) }))
						table.insert(out_nodes, generast.Freeze(inner))
					end
				end
			end
		end

		if not any_matched then
			return nil
		end
		return out_nodes
	end)
end

return coc6
