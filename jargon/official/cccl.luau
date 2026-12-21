-- Official Jargon: ccfolia-compatible status mutations and generic dice rolls (cccl)

local ok_g, generast = pcall(require, "generast")
if not ok_g then
	generast = require("../lib/generast")
end

local ok_a, abcd = pcall(require, "abcd")
if not ok_a then
	abcd = require("../lib/abcd")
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

local function format_desugared(ast, resolver, depth)
	depth = depth or 0
	if type(ast) ~= "table" then
		return tostring(ast)
	end
	local t = ast.type
	if t == "Literal" then
		return tostring(ast.value)
	elseif t == "Ref" then
		if depth >= 16 or type(resolver) ~= "function" then
			return "{" .. tostring(ast.name) .. "}"
		end
		local val, status = resolver(ast.name)
		if status ~= "ok" or val == nil then
			return "{" .. tostring(ast.name) .. "}"
		end
		if type(val) == "number" then
			return tostring(val)
		elseif type(val) == "string" then
			local num = tonumber(val)
			if num ~= nil then
				return tostring(num)
			end
			local ok_p, sub_ast = pcall(abcd.parse, val)
			if ok_p then
				return format_desugared(sub_ast, resolver, depth + 1)
			end
		end
		return tostring(val)
	elseif t == "SumDice" then
		local c = if type(ast.count) == "table" then format_desugared(ast.count, resolver, depth) else tostring(ast.count)
		local s = if type(ast.sides) == "table" then format_desugared(ast.sides, resolver, depth) else tostring(ast.sides)
		return c .. "D" .. s
	elseif t == "EachDice" then
		local c = if type(ast.count) == "table" then format_desugared(ast.count, resolver, depth) else tostring(ast.count)
		local s = if type(ast.sides) == "table" then format_desugared(ast.sides, resolver, depth) else tostring(ast.sides)
		return c .. "B" .. s
	elseif t == "TallyDice" then
		local c = if type(ast.count) == "table" then format_desugared(ast.count, resolver, depth) else tostring(ast.count)
		local s = if type(ast.sides) == "table" then format_desugared(ast.sides, resolver, depth) else tostring(ast.sides)
		return c .. "TZ" .. s
	elseif t == "Choice" then
		local count = ast.count or 1
		local count_str = if type(count) == "table"
			then format_desugared(count, resolver, depth)
			elseif count == 1 then ""
			else tostring(count)
		return "choice" .. count_str .. "(" .. table.concat(ast.items or {}, ", ") .. ")"
	elseif t == "Neg" then
		local inner = format_desugared(ast.expr, resolver, depth)
		if ast.expr.type == "Add" then
			return "-(" .. inner .. ")"
		end
		return "-" .. inner
	elseif t == "Not" then
		return "!(" .. format_desugared(ast.expr, resolver, depth) .. ")"
	elseif t == "Add" then
		local l = format_desugared(ast.left, resolver, depth)
		local r = format_desugared(ast.right, resolver, depth)
		if ast.right.type == "Neg" or string.sub(r, 1, 1) == "-" then
			return l .. r
		elseif string.sub(r, 1, 1) == "+" then
			return l .. r
		end
		return l .. "+" .. r
	elseif t == "Mul" or t == "Div" then
		local sym = if t == "Mul" then "*" else "/"
		local l = format_desugared(ast.left, resolver, depth)
		local r = format_desugared(ast.right, resolver, depth)
		if ast.left.type == "Add" then
			l = "(" .. l .. ")"
		end
		if ast.right.type == "Add" or (t == "Div" and (ast.right.type == "Mul" or ast.right.type == "Div")) then
			r = "(" .. r .. ")"
		end
		return l .. sym .. r
	elseif t == "Eq" or t == "Greater" or t == "GreaterEq" or t == "Less" or t == "LessEq" then
		local sym = if t == "Eq"
			then "="
			elseif t == "Greater" then ">"
			elseif t == "GreaterEq" then ">="
			elseif t == "Less" then "<"
			else "<="
		return format_desugared(ast.left, resolver, depth) .. sym .. format_desugared(ast.right, resolver, depth)
	end
	return ""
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

local function status_state_key(key)
	local max_base = string.match(key, "^(.+)%.max$")
	if max_base ~= nil and max_base ~= "" then
		return "me.status." .. max_base .. ".max"
	end
	return "me.status." .. key .. ".value"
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
			local max_base = string.match(ref, "^(.+)%.max$")
			if max_base ~= nil and max_base ~= "" then
				add_key("me.status." .. max_base .. ".max")
			else
				add_key("me.status." .. ref .. ".value")
				add_key("me.parameter." .. ref)
			end
		end
	end
	for _, line in ipairs(split_lines(text)) do
		local st = parse_status_line(line)
		if st ~= nil then
			add_key(status_state_key(st.key))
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

					local state_key = status_state_key(status_cmd.key)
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
						local orig_expr = trim(line)
						local desugared = format_desugared(status_cmd.ast, resolver)
						local has_refs = #abcd.refs(status_cmd.ast) > 0
						local desugared_part = if (#res.rolls > 0 or has_refs) and desugared ~= ""
							then " (" .. desugared .. ")"
							else ""
						local dice_part = if #res.rolls > 0 then " ＞ " .. res.text else ""
						local rendered = orig_expr
							.. desugared_part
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
						local orig_expr = trim(line)
						local desugared = format_desugared(dice_cmd.ast, resolver)
						local result_tail = (if desugared ~= "" then "(" .. desugared .. ") ＞ " else "＞ ") .. res.text
						if type(res.value) == "boolean" then
							local color = if res.value then 0x2196f3ff else 0xf44336ff
							table.insert(
								out_nodes,
								generast.Freeze({
									generast.Text(orig_expr .. " "),
									generast.TextColor(color, { generast.Text(result_tail) }),
								})
							)
						else
							table.insert(out_nodes, generast.Freeze({ generast.Text(orig_expr .. " " .. result_tail) }))
						end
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
