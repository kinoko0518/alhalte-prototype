-- Official Jargon: Emoklore TRPG (emoklore)

local ok_g, generast = pcall(require, "generast")
if not ok_g then
	generast = require("../../../../../jargon/lib/generast")
end

local ok_a, abcd = pcall(require, "abcd")
if not ok_a then
	abcd = require("../../../../../jargon/lib/abcd")
end

local emoklore = {
	name = "emoklore",
	label = "エモクロアTRPG",
	description = "エモクロア判定 (nDM<=目標値)",
	icon = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><style>svg{color:#44474e}@media(prefers-color-scheme:dark){svg{color:#c4c6d0}}</style><polygon points="12 2 20 12 12 22 4 12 12 2"/><path d="M12 2v20M4 12h16"/></svg>',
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

-- Parse Emoklore command:
-- (s|S?){N}DM<=EXPR [〈技能〉 or 【技能】 or skill]
local function parse_emoklore_line(line)
	local s = normalize_line(line)
	local lower = string.lower(s)

	local secret = false
	local rest = s
	local rest_lower = lower
	if string.sub(rest_lower, 1, 1) == "s" then
		secret = true
		rest = string.sub(rest, 2)
		rest_lower = string.sub(rest_lower, 2)
	end

	local count_str, after_dm = string.match(rest_lower, "^(%d+)dm(.*)$")
	if count_str == nil then
		-- Also allow DM<=target as 1DM<=target
		local tail = string.match(rest_lower, "^dm(.*)$")
		if tail == nil then
			return nil
		end
		count_str = "1"
		after_dm = tail
		-- Preserve original case for trailing skill
		rest = string.sub(rest, 3)
	else
		rest = string.sub(rest, #count_str + 3)
	end

	local count = math.floor(tonumber(count_str) or 0)
	if count < 1 or count > 100 then
		return nil
	end

	local after_cmd = trim(rest)
	if string.sub(after_cmd, 1, 2) ~= "<=" then
		return nil
	end

	local rhs = trim(string.sub(after_cmd, 3))
	if rhs == "" then
		return nil
	end

	local target_expr = rhs
	local skill = nil

	local b_start_angle = string.find(rhs, "〈", 1, true)
	local b_start_sq = string.find(rhs, "【", 1, true)
	if b_start_angle ~= nil and (b_start_sq == nil or b_start_angle < b_start_sq) then
		target_expr = trim(string.sub(rhs, 1, b_start_angle - 1))
		local b_end = string.find(rhs, "〉", b_start_angle + 3, true)
		if b_end ~= nil then
			skill = string.sub(rhs, b_start_angle + 3, b_end - 1)
		else
			skill = trim(string.sub(rhs, b_start_angle))
		end
	elseif b_start_sq ~= nil then
		target_expr = trim(string.sub(rhs, 1, b_start_sq - 1))
		local b_end = string.find(rhs, "】", b_start_sq + 3, true)
		if b_end ~= nil then
			skill = string.sub(rhs, b_start_sq + 3, b_end - 1)
		else
			skill = trim(string.sub(rhs, b_start_sq))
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
		count = count,
		target_ast = target_ast,
		skill = skill,
	}
end

local function score_die(d, target)
	if d == 1 then
		return 2
	elseif d == 10 then
		return -1
	elseif d <= target then
		return 1
	else
		return 0
	end
end

local function judge_emoklore(score)
	if score < 0 then
		return "ファンブル", 0xe53935ff
	elseif score == 0 then
		return "失敗", 0xf44336ff
	elseif score == 1 then
		return "シングル", 0x2196f3ff
	elseif score == 2 then
		return "ダブル", 0x039be5ff
	elseif score == 3 then
		return "トリプル", 0x2979ffff
	elseif score <= 9 then
		return "ミラクル", 0xab47bcff
	else
		return "カタストロフ", 0xec407aff
	end
end

function emoklore.declare(input)
	local text = if type(input) == "string" then input else generast.to_plain_text(input)
	for _, line in ipairs(split_lines(text)) do
		if parse_emoklore_line(line) ~= nil then
			return { "me.status.*", "me.parameter.*", "me.secret.pepper" }
		end
	end
	return {}
end

function emoklore.run(ast, ctx)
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
			local parsed = parse_emoklore_line(line)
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
						local rolls = {}
						local roll_strs = {}
						local total_score = 0
						for _ = 1, parsed.count do
							local d = if salt ~= nil then fn_random(1, 10, salt) else fn_random(1, 10)
							table.insert(rolls, d)
							table.insert(roll_strs, tostring(d))
							total_score += score_die(d, target)
						end

						local degree, color = judge_emoklore(total_score)
						local orig_expr = trim(line)
						local desugared = "(" .. tostring(parsed.count) .. "DM<=" .. tostring(target) .. ")"

						local inner = {}
						if parsed.secret then
							table.insert(inner, generast.Pill(0x787878ff, { generast.Text("シークレット") }))
							table.insert(inner, generast.Text(" "))
						end
						table.insert(inner, generast.Text(orig_expr .. " "))
						table.insert(
							inner,
							generast.TextColor(color, {
								generast.Text(
									desugared
										.. " ＞ ["
										.. table.concat(roll_strs, ", ")
										.. "] ＞ 成功値"
										.. tostring(total_score)
										.. " ＞ "
										.. degree
								),
							})
						)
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

return emoklore
