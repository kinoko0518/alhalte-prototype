-- Official Jargon: Call of Cthulhu 7th Edition (coc7)

local ok_g, generast = pcall(require, "generast")
if not ok_g then
	generast = require("../../../../../jargon/lib/generast")
end

local ok_a, abcd = pcall(require, "abcd")
if not ok_a then
	abcd = require("../../../../../jargon/lib/abcd")
end

local coc7 = {
	name = "coc7",
	label = "新クトゥルフ神話TRPG 第7版",
	description = "CoC7 判定 (CC/CCB ボーナス・ペナルティダイス対応)",
	icon = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><style>svg{color:#44474e}@media(prefers-color-scheme:dark){svg{color:#c4c6d0}}</style><polygon points="12 2 15.1 8.4 22 9.3 17 14.1 18.2 21 12 17.7 5.8 21 7 14.1 2 9.3 8.9 8.4 12 2"/><circle cx="12" cy="12" r="2.5"/></svg>',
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

-- Parse CoC7 command:
-- (S?)(CC|CCB|CCB1|CCB2|CCP|CCP1|CCP2|CC+N|CC-N)<=EXPR [【技能】 or skill]
local function parse_coc7_line(line)
	local s = normalize_line(line)
	local lower = string.lower(s)

	local secret = false
	local rest = s
	local rest_lower = lower
	if string.sub(rest_lower, 1, 3) == "scc" then
		secret = true
		rest = string.sub(rest, 2)
		rest_lower = string.sub(rest_lower, 2)
	end

	if string.sub(rest_lower, 1, 2) ~= "cc" then
		return nil
	end

	local pos = 3
	local bp = 0
	local cmd_label = "CC"
	local ch = string.sub(rest_lower, pos, pos)

	if ch == "b" then
		pos += 1
		local d_start = pos
		while pos <= #rest_lower do
			local d = string.sub(rest_lower, pos, pos)
			if d >= "0" and d <= "9" then
				pos += 1
			else
				break
			end
		end
		local num_str = string.sub(rest_lower, d_start, pos - 1)
		bp = if num_str ~= "" then math.floor(tonumber(num_str) or 1) else 1
		cmd_label = "CCB" .. num_str
	elseif ch == "p" then
		pos += 1
		local d_start = pos
		while pos <= #rest_lower do
			local d = string.sub(rest_lower, pos, pos)
			if d >= "0" and d <= "9" then
				pos += 1
			else
				break
			end
		end
		local num_str = string.sub(rest_lower, d_start, pos - 1)
		bp = -(if num_str ~= "" then math.floor(tonumber(num_str) or 1) else 1)
		cmd_label = "CCP" .. num_str
	elseif ch == "+" or ch == "-" then
		local sign = if ch == "+" then 1 else -1
		pos += 1
		local d_start = pos
		while pos <= #rest_lower do
			local d = string.sub(rest_lower, pos, pos)
			if d >= "0" and d <= "9" then
				pos += 1
			else
				break
			end
		end
		local num_str = string.sub(rest_lower, d_start, pos - 1)
		if num_str == "" then
			return nil
		end
		bp = sign * math.floor(tonumber(num_str) or 0)
		cmd_label = "CC" .. ch .. num_str
	end

	if math.abs(bp) > 10 then
		return nil
	end

	local after_cmd = trim(string.sub(rest, pos))
	if string.sub(after_cmd, 1, 2) ~= "<=" then
		return nil
	end

	local rhs = trim(string.sub(after_cmd, 3))
	if rhs == "" then
		return nil
	end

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
		cmd = cmd_label,
		bp = bp,
		target_ast = target_ast,
		skill = skill,
	}
end

local function roll_coc7(bp, fn_random, salt)
	local function rnd(a, b)
		if salt ~= nil then
			return fn_random(a, b, salt)
		end
		return fn_random(a, b)
	end

	if bp == 0 then
		local r = rnd(1, 100)
		return r, nil
	end

	local ones = rnd(1, 10) % 10
	local count = 1 + math.abs(bp)
	local candidates = {}
	for _ = 1, count do
		local tens = rnd(1, 10) - 1
		local val = if tens == 0 and ones == 0 then 100 else (tens * 10 + ones)
		table.insert(candidates, val)
	end

	local chosen = candidates[1]
	for i = 2, #candidates do
		if bp > 0 then
			if candidates[i] < chosen then
				chosen = candidates[i]
			end
		else
			if candidates[i] > chosen then
				chosen = candidates[i]
			end
		end
	end

	return chosen, candidates
end

local function judge_coc7(r, target)
	if r == 1 then
		return "クリティカル", 0x2979ffff
	end
	if (target < 50 and r >= 96) or r == 100 then
		return "ファンブル", 0xe53935ff
	end
	if r <= math.floor(target / 5) then
		return "イクストリーム成功", 0x00acc1ff
	elseif r <= math.floor(target / 2) then
		return "ハード成功", 0x039be5ff
	elseif r <= target then
		return "レギュラー成功", 0x2196f3ff
	else
		return "失敗", 0xf44336ff
	end
end

function coc7.declare(input)
	local text = if type(input) == "string" then input else generast.to_plain_text(input)
	for _, line in ipairs(split_lines(text)) do
		if parse_coc7_line(line) ~= nil then
			return { "me.status.*", "me.parameter.*", "me.secret.pepper" }
		end
	end
	return {}
end

function coc7.run(ast, ctx)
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
			local parsed = parse_coc7_line(line)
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
						local r, candidates = roll_coc7(parsed.bp, fn_random, salt)
						local judgement, color = judge_coc7(r, target)
						local orig_expr = trim(line)
						local desugared = "(1D100<=" .. tostring(target) .. ")"
						if parsed.bp ~= 0 then
							desugared = desugared .. " ボーナス・ペナルティダイス[" .. tostring(parsed.bp) .. "]"
						end

						local roll_detail = tostring(r)
						if candidates ~= nil then
							local strs = {}
							for _, c in ipairs(candidates) do
								table.insert(strs, tostring(c))
							end
							roll_detail = table.concat(strs, ", ") .. " ＞ " .. tostring(r)
						end

						local inner = {}
						if parsed.secret then
							table.insert(inner, generast.Pill(0x787878ff, { generast.Text("シークレット") }))
							table.insert(inner, generast.Text(" "))
						end
						table.insert(inner, generast.Text(orig_expr .. " "))
						table.insert(
							inner,
							generast.TextColor(color, {
								generast.Text(desugared .. " ＞ " .. roll_detail .. " ＞ " .. judgement),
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

return coc7
