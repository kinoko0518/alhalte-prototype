-- Official Jargon: ccfolia-compatible status mutations and generic dice rolls (cccl)

local ok_g, generast = pcall(require, "generast")
if not ok_g then
	generast = require("../../../../../jargon/lib/generast")
end

local ok_a, abcd = pcall(require, "abcd")
if not ok_a then
	abcd = require("../../../../../jargon/lib/abcd")
end

local cccl = {
	name = "cccl",
	label = "汎用ダイス・ステータス操作",
	description = "汎用ダイスロール (2D6 等) および :HP-3 形式のステータス増減",
	icon = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><style>svg{color:#44474e}@media(prefers-color-scheme:dark){svg{color:#c4c6d0}}</style><rect x="3" y="3" width="18" height="18" rx="3"/><circle cx="8.5" cy="8.5" r="1.2" fill="currentColor" stroke="none"/><circle cx="15.5" cy="8.5" r="1.2" fill="currentColor" stroke="none"/><circle cx="12" cy="12" r="1.2" fill="currentColor" stroke="none"/><circle cx="8.5" cy="15.5" r="1.2" fill="currentColor" stroke="none"/><circle cx="15.5" cy="15.5" r="1.2" fill="currentColor" stroke="none"/></svg>',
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

local function normalize_expr(s)
	s = string.gsub(s, "＋", "+")
	s = string.gsub(s, "－", "-")
	s = string.gsub(s, "＊", "*")
	s = string.gsub(s, "／", "/")
	s = string.gsub(s, "（", "(")
	s = string.gsub(s, "）", ")")
	s = string.gsub(s, "＜＝", "<=")
	s = string.gsub(s, "＞＝", ">=")
	s = string.gsub(s, "＝", "=")
	s = string.gsub(s, "＜", "<")
	s = string.gsub(s, "＞", ">")
	s = string.gsub(s, "｛", "{")
	s = string.gsub(s, "｝", "}")
	return s
end

-- Extract leading expression token (allowing spaces inside (...), [...], or {...}), plus optional trailing comment.
local function split_expr_and_comment(s)
	local len = #s
	local depth = 0
	local i = 1
	while i <= len do
		local ch = string.sub(s, i, i)
		if ch == "(" or ch == "[" or ch == "{" then
			depth += 1
		elseif ch == ")" or ch == "]" or ch == "}" then
			if depth > 0 then
				depth -= 1
			end
		elseif depth == 0 and (ch == " " or ch == "\t") then
			local expr = trim(string.sub(s, 1, i - 1))
			local comment = trim(string.sub(s, i + 1))
			if comment == "" then
				comment = nil
			end
			return expr, comment
		end
		i += 1
	end
	return trim(s), nil
end

local function parse_status_line(line)
	local s = trim(line)
	if string.sub(s, 1, 1) ~= ":" then
		return nil
	end
	local body = string.sub(s, 2)
	-- Find first +, -, or = separating key from expression
	local op_pos = string.find(body, "[%+%-=]")
	if op_pos == nil or op_pos == 1 then
		return nil
	end
	local key = trim(string.sub(body, 1, op_pos - 1))
	local op = string.sub(body, op_pos, op_pos)
	local rhs = trim(string.sub(body, op_pos + 1))
	if key == "" or rhs == "" then
		return nil
	end

	local expr_raw, comment = split_expr_and_comment(rhs)
	local expr = normalize_expr(expr_raw)
	local ok_parse, ast = pcall(abcd.parse, expr)
	if not ok_parse then
		return nil
	end

	return {
		kind = "status",
		raw_cmd = ":" .. key .. op .. expr_raw,
		key = key,
		op = op,
		ast = ast,
		comment = comment,
	}
end

local function parse_generic_dice_line(line)
	local s = trim(line)
	if s == "" then
		return nil
	end
	local expr_raw, comment = split_expr_and_comment(s)
	local expr = normalize_expr(expr_raw)
	local ok_parse, ast = pcall(abcd.parse, expr)
	if not ok_parse then
		return nil
	end
	if not abcd.has_dice(ast) then
		return nil
	end
	return {
		kind = "dice",
		expr = expr_raw,
		ast = ast,
		comment = comment,
	}
end

function cccl.declare(input)
	local text = if type(input) == "string" then input else generast.to_plain_text(input)
	local keys = {}
	local seen = {}
	local function add_key(k)
		if not seen[k] then
			seen[k] = true
			table.insert(keys, k)
		end
	end
	local function add_refs(ast)
		for _, ref in ipairs(abcd.refs(ast)) do
			local max_base = string.match(ref, "^(.+)[%.%-]max$")
			if max_base ~= nil and max_base ~= "" then
				add_key("me.status." .. max_base .. "-max")
			end
			add_key("me.status." .. ref .. "-current")
			add_key("me.parameter." .. ref)
		end
	end
	for _, line in ipairs(split_lines(text)) do
		local st = parse_status_line(line)
		if st ~= nil then
			add_key("me.status." .. st.key .. "-current")
			add_refs(st.ast)
		else
			local dice = parse_generic_dice_line(line)
			if dice ~= nil then
				add_refs(dice.ast)
			end
		end
	end
	return keys
end

function cccl.run(ast, ctx)
	local fn_read = (ctx and ctx.read) or read
	local fn_delta = (ctx and ctx.delta) or delta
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

			local status_cmd = parse_status_line(line)
			if status_cmd ~= nil then
				local ok_eval, res = pcall(abcd.evald, status_cmd.ast, fn_random, resolver)
				if not ok_eval then
					local err_s = tostring(res)
					if string.find(err_s, "denied reference", 1, true) ~= nil then
						any_matched = true
						table.insert(
							out_nodes,
							generast.Freeze({
								generast.Pill(0x787878ff, { generast.Text(status_cmd.key .. ": 権限がありません") }),
							})
						)
					else
						table.insert(out_nodes, generast.Text(line))
					end
				else
					any_matched = true
					local amount = math.floor(tonumber(res.value) or 0)
					if #res.rolls > 0 and type(fn_attribute) == "function" then
						fn_attribute("staging.diceroll", "diceroll")
					end

					local state_key = "me.status." .. status_cmd.key .. "-current"
					local cur_val, cur_status = nil, "missing"
					if type(fn_read) == "function" then
						cur_val, cur_status = fn_read(state_key)
					end

					if cur_status == "denied" then
						table.insert(
							out_nodes,
							generast.Freeze({
								generast.Pill(0x787878ff, { generast.Text(status_cmd.key .. ": 権限がありません") }),
							})
						)
					else
						local old_num = tonumber(cur_val) or 0
						local new_num
						if status_cmd.op == "+" then
							new_num = old_num + amount
						elseif status_cmd.op == "-" then
							new_num = old_num - amount
						else
							new_num = amount
						end

						if type(fn_delta) == "function" then
							local write_val = if type(cur_val) == "string" then tostring(new_num) else new_num
							fn_delta(state_key, write_val)
						end

						local old_label = if cur_status == "missing" and status_cmd.op == "="
							then "(未設定)"
							else tostring(old_num)
						local comment_part = if status_cmd.comment ~= nil then " " .. status_cmd.comment else ""
						local dice_part = if #res.rolls > 0 then " ＞ " .. res.text else ""
						local rendered = status_cmd.raw_cmd
							.. comment_part
							.. dice_part
							.. " ＞ "
							.. status_cmd.key
							.. ": "
							.. old_label
							.. " → "
							.. tostring(new_num)
						table.insert(out_nodes, generast.Freeze({ generast.Text(rendered) }))
					end
				end
			else
				local dice_cmd = parse_generic_dice_line(line)
				if dice_cmd ~= nil then
					local ok_eval, res = pcall(abcd.evald, dice_cmd.ast, fn_random, resolver)
					if not ok_eval then
						local err_s = tostring(res)
						if string.find(err_s, "denied reference", 1, true) ~= nil then
							any_matched = true
							table.insert(
								out_nodes,
								generast.Freeze({
									generast.Pill(0x787878ff, { generast.Text("ステータス非公開") }),
								})
							)
						else
							table.insert(out_nodes, generast.Text(line))
						end
					else
						any_matched = true
						if type(fn_attribute) == "function" then
							fn_attribute("staging.diceroll", "diceroll")
						end
						local comment_part = if dice_cmd.comment ~= nil then " " .. dice_cmd.comment else ""
						local rendered = dice_cmd.expr .. comment_part .. " ＞ " .. res.text
						table.insert(out_nodes, generast.Freeze({ generast.Text(rendered) }))
					end
				else
					table.insert(out_nodes, generast.Text(line))
				end
			end
		end

		if not any_matched then
			return nil
		end
		return out_nodes
	end)
end

return cccl
