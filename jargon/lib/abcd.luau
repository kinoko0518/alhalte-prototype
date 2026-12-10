-- Alternative BCDice (abcd): DiceAST, recursive-descent parser, and evaluators.

local abcd = {}

-- DiceAST constructors (15 variants)

function abcd.Literal(n)
	return { type = "Literal", value = n }
end

function abcd.SumDice(a, b)
	return { type = "SumDice", count = a, sides = b }
end

function abcd.EachDice(a, b)
	return { type = "EachDice", count = a, sides = b }
end

function abcd.TallyDice(a, y)
	return { type = "TallyDice", count = a, sides = y }
end

function abcd.Choice(items, count)
	return { type = "Choice", items = items, count = count or 1 }
end

function abcd.Add(l, r)
	return { type = "Add", left = l, right = r }
end

function abcd.Mul(l, r)
	return { type = "Mul", left = l, right = r }
end

function abcd.Div(l, r)
	return { type = "Div", left = l, right = r }
end

function abcd.Neg(x)
	return { type = "Neg", expr = x }
end

function abcd.Eq(l, r)
	return { type = "Eq", left = l, right = r }
end

function abcd.Not(x)
	return { type = "Not", expr = x }
end

function abcd.Greater(l, r)
	return { type = "Greater", left = l, right = r }
end

function abcd.GreaterEq(l, r)
	return { type = "GreaterEq", left = l, right = r }
end

function abcd.Less(l, r)
	return { type = "Less", left = l, right = r }
end

function abcd.LessEq(l, r)
	return { type = "LessEq", left = l, right = r }
end

abcd.ast = {
	Literal = abcd.Literal,
	SumDice = abcd.SumDice,
	EachDice = abcd.EachDice,
	TallyDice = abcd.TallyDice,
	Choice = abcd.Choice,
	Add = abcd.Add,
	Mul = abcd.Mul,
	Div = abcd.Div,
	Neg = abcd.Neg,
	Eq = abcd.Eq,
	Not = abcd.Not,
	Greater = abcd.Greater,
	GreaterEq = abcd.GreaterEq,
	Less = abcd.Less,
	LessEq = abcd.LessEq,
}

local function trim(s)
	return (string.gsub(s, "^%s*(.-)%s*$", "%1"))
end

-- Recursive-descent parser for dice/arithmetic/comparison formulas
function abcd.parse(formula)
	if type(formula) ~= "string" then
		error("abcd.parse: formula must be a string")
	end

	local len = #formula
	local pos = 1

	local function skip_ws()
		while pos <= len do
			local b = string.byte(formula, pos)
			if b == 32 or b == 9 or b == 10 or b == 13 then
				pos += 1
			else
				break
			end
		end
	end

	local function peek()
		skip_ws()
		if pos > len then
			return nil
		end
		return string.sub(formula, pos, pos)
	end

	local function starts_with_ci(word)
		local wlen = #word
		if pos + wlen - 1 > len then
			return false
		end
		return string.lower(string.sub(formula, pos, pos + wlen - 1)) == string.lower(word)
	end

	local parse_comparison

	local function parse_number_literal()
		local start_pos = pos
		local has_dot = false
		while pos <= len do
			local b = string.byte(formula, pos)
			if b >= 48 and b <= 57 then
				pos += 1
			elseif b == 46 and not has_dot then
				has_dot = true
				pos += 1
			else
				break
			end
		end
		local num_str = string.sub(formula, start_pos, pos - 1)
		local num = tonumber(num_str)
		if num == nil then
			error("abcd.parse: invalid number '" .. num_str .. "'")
		end
		return num
	end

	local function parse_choice()
		pos += 6 -- consume "choice"
		skip_ws()
		local count = 1
		-- optional {N} or N
		if pos <= len and string.sub(formula, pos, pos) == "{" then
			pos += 1
			skip_ws()
			local num = parse_number_literal()
			skip_ws()
			if string.sub(formula, pos, pos) ~= "}" then
				error("abcd.parse: expected '}' after choice count")
			end
			pos += 1
			count = math.floor(num)
		elseif pos <= len then
			local b = string.byte(formula, pos)
			if b >= 48 and b <= 57 then
				count = math.floor(parse_number_literal())
			end
		end

		skip_ws()
		local open_ch = string.sub(formula, pos, pos)
		if open_ch ~= "(" and open_ch ~= "[" then
			error("abcd.parse: expected '(' after choice")
		end
		local close_ch = if open_ch == "(" then ")" else "]"
		pos += 1

		local items = {}
		local depth = 1
		local item_start = pos
		while pos <= len and depth > 0 do
			local ch = string.sub(formula, pos, pos)
			if ch == "(" or ch == "[" then
				depth += 1
				pos += 1
			elseif ch == ")" or ch == "]" then
				depth -= 1
				if depth == 0 then
					if ch ~= close_ch then
						error("abcd.parse: mismatched bracket in choice")
					end
					local item = trim(string.sub(formula, item_start, pos - 1))
					if item ~= "" then
						table.insert(items, item)
					end
					pos += 1
					break
				end
				pos += 1
			elseif ch == "," and depth == 1 then
				local item = trim(string.sub(formula, item_start, pos - 1))
				table.insert(items, item)
				pos += 1
				item_start = pos
			else
				pos += 1
			end
		end

		if depth ~= 0 then
			error("abcd.parse: unterminated choice(...)")
		end
		if #items == 0 then
			error("abcd.parse: choice requires at least one item")
		end

		return abcd.Choice(items, count)
	end

	local function parse_dice_sides()
		if pos <= len and string.sub(formula, pos, pos) == "(" then
			pos += 1
			local inner = parse_comparison()
			skip_ws()
			if pos > len or string.sub(formula, pos, pos) ~= ")" then
				error("abcd.parse: expected ')' after dice sides")
			end
			pos += 1
			return inner
		elseif pos <= len then
			local b = string.byte(formula, pos)
			if b >= 48 and b <= 57 then
				return math.floor(parse_number_literal())
			end
		end
		error("abcd.parse: expected dice sides at position " .. tostring(pos))
	end

	local function maybe_parse_dice_suffix(count_val)
		if pos > len then
			return nil
		end
		if starts_with_ci("tz") then
			pos += 2
			local sides = parse_dice_sides()
			return abcd.TallyDice(count_val, sides)
		end
		local ch = string.lower(string.sub(formula, pos, pos))
		if ch == "d" then
			pos += 1
			local sides = parse_dice_sides()
			return abcd.SumDice(count_val, sides)
		elseif ch == "b" then
			pos += 1
			local sides = parse_dice_sides()
			return abcd.EachDice(count_val, sides)
		end
		return nil
	end

	local function parse_primary()
		skip_ws()
		if pos > len then
			error("abcd.parse: unexpected end of formula")
		end

		if starts_with_ci("choice") then
			local next_pos = pos + 6
			local next_ch = if next_pos <= len then string.sub(formula, next_pos, next_pos) else ""
			if
				next_ch == "("
				or next_ch == "["
				or next_ch == "{"
				or next_ch == " "
				or (next_ch >= "0" and next_ch <= "9")
			then
				return parse_choice()
			end
		end

		local ch = string.sub(formula, pos, pos)
		if ch == "(" then
			pos += 1
			local expr = parse_comparison()
			skip_ws()
			if pos > len or string.sub(formula, pos, pos) ~= ")" then
				error("abcd.parse: expected ')' at position " .. tostring(pos))
			end
			pos += 1
			local dice_node = maybe_parse_dice_suffix(expr)
			if dice_node ~= nil then
				return dice_node
			end
			return expr
		end

		local b = string.byte(formula, pos)
		if b >= 48 and b <= 57 then
			local num = parse_number_literal()
			local dice_node = maybe_parse_dice_suffix(num)
			if dice_node ~= nil then
				return dice_node
			end
			return abcd.Literal(num)
		end

		error("abcd.parse: unexpected character '" .. ch .. "' at position " .. tostring(pos))
	end

	local function parse_unary()
		local ch = peek()
		if ch == "-" then
			pos += 1
			return abcd.Neg(parse_unary())
		elseif ch == "+" then
			pos += 1
			return parse_unary()
		elseif ch == "!" then
			pos += 1
			return abcd.Not(parse_unary())
		end
		return parse_primary()
	end

	local function parse_mul()
		local left = parse_unary()
		while true do
			local ch = peek()
			if ch == "*" then
				pos += 1
				left = abcd.Mul(left, parse_unary())
			elseif ch == "/" then
				pos += 1
				left = abcd.Div(left, parse_unary())
			else
				break
			end
		end
		return left
	end

	local function parse_add()
		local left = parse_mul()
		while true do
			local ch = peek()
			if ch == "+" then
				pos += 1
				left = abcd.Add(left, parse_mul())
			elseif ch == "-" then
				pos += 1
				left = abcd.Add(left, abcd.Neg(parse_mul()))
			else
				break
			end
		end
		return left
	end

	parse_comparison = function()
		local left = parse_add()
		skip_ws()
		if pos > len then
			return left
		end
		local two = string.sub(formula, pos, math.min(len, pos + 1))
		if two == "==" then
			pos += 2
			return abcd.Eq(left, parse_add())
		elseif two == "!=" or two == "<>" then
			pos += 2
			return abcd.Not(abcd.Eq(left, parse_add()))
		elseif two == ">=" then
			pos += 2
			return abcd.GreaterEq(left, parse_add())
		elseif two == "<=" then
			pos += 2
			return abcd.LessEq(left, parse_add())
		end

		local one = string.sub(formula, pos, pos)
		if one == "=" then
			pos += 1
			return abcd.Eq(left, parse_add())
		elseif one == ">" then
			pos += 1
			return abcd.Greater(left, parse_add())
		elseif one == "<" then
			pos += 1
			return abcd.Less(left, parse_add())
		end

		return left
	end

	local ast = parse_comparison()
	skip_ws()
	if pos <= len then
		error("abcd.parse: unexpected trailing input '" .. string.sub(formula, pos) .. "'")
	end
	return ast
end

local function ensure_ast(formula_or_ast)
	if type(formula_or_ast) == "table" and formula_or_ast.type ~= nil then
		return formula_or_ast
	end
	return abcd.parse(formula_or_ast)
end

function abcd.has_dice(formula_or_ast)
	local node = ensure_ast(formula_or_ast)
	local t = node.type
	if t == "SumDice" or t == "EachDice" or t == "TallyDice" or t == "Choice" then
		return true
	elseif t == "Literal" then
		return false
	elseif t == "Neg" or t == "Not" then
		return abcd.has_dice(node.expr)
	else
		return abcd.has_dice(node.left) or abcd.has_dice(node.right)
	end
end

local function to_bool(v)
	if type(v) == "boolean" then
		return v
	elseif type(v) == "number" then
		return v ~= 0
	elseif type(v) == "table" then
		return #v > 0
	elseif type(v) == "string" then
		return v ~= ""
	end
	return false
end

local function eval_nodice(node, int_mode)
	local t = node.type
	if t == "Literal" then
		return if int_mode then math.floor(node.value) else node.value
	elseif t == "SumDice" or t == "EachDice" or t == "TallyDice" or t == "Choice" then
		error("abcd: dice node '" .. t .. "' is not allowed in eval/evalf")
	elseif t == "Neg" then
		return -eval_nodice(node.expr, int_mode)
	elseif t == "Not" then
		return not to_bool(eval_nodice(node.expr, int_mode))
	elseif t == "Add" then
		return eval_nodice(node.left, int_mode) + eval_nodice(node.right, int_mode)
	elseif t == "Mul" then
		return eval_nodice(node.left, int_mode) * eval_nodice(node.right, int_mode)
	elseif t == "Div" then
		local r = eval_nodice(node.right, int_mode)
		if r == 0 then
			error("abcd: division by zero")
		end
		local l = eval_nodice(node.left, int_mode)
		if int_mode then
			return math.floor(l / r)
		else
			return l / r
		end
	elseif t == "Eq" then
		return eval_nodice(node.left, int_mode) == eval_nodice(node.right, int_mode)
	elseif t == "Greater" then
		return eval_nodice(node.left, int_mode) > eval_nodice(node.right, int_mode)
	elseif t == "GreaterEq" then
		return eval_nodice(node.left, int_mode) >= eval_nodice(node.right, int_mode)
	elseif t == "Less" then
		return eval_nodice(node.left, int_mode) < eval_nodice(node.right, int_mode)
	elseif t == "LessEq" then
		return eval_nodice(node.left, int_mode) <= eval_nodice(node.right, int_mode)
	end
	error("abcd: unknown AST node type '" .. tostring(t) .. "'")
end

-- Evaluate formula/AST without dice, returning an integer
function abcd.eval(formula_or_ast)
	local ast = ensure_ast(formula_or_ast)
	local v = eval_nodice(ast, true)
	if type(v) == "boolean" then
		return if v then 1 else 0
	end
	return math.floor(v)
end

-- Evaluate formula/AST without dice, returning a float
function abcd.evalf(formula_or_ast)
	local ast = ensure_ast(formula_or_ast)
	local v = eval_nodice(ast, false)
	if type(v) == "boolean" then
		return if v then 1.0 else 0.0
	end
	return v
end

local MAX_DICE_COUNT = 1000
local MAX_DICE_SIDES = 1000000

local function resolve_rng(rng)
	if type(rng) == "function" then
		return rng
	end
	if type(random) == "function" then
		return random
	end
	return math.random
end

local function compare_op(op, l, r)
	if op == "Eq" then
		return l == r
	elseif op == "Greater" then
		return l > r
	elseif op == "GreaterEq" then
		return l >= r
	elseif op == "Less" then
		return l < r
	elseif op == "LessEq" then
		return l <= r
	end
	error("abcd: unknown comparison op '" .. tostring(op) .. "'")
end

local function op_symbol(op)
	if op == "Eq" then
		return "="
	elseif op == "Greater" then
		return ">"
	elseif op == "GreaterEq" then
		return ">="
	elseif op == "Less" then
		return "<"
	elseif op == "LessEq" then
		return "<="
	end
	return "?"
end

-- Evaluate formula/AST with dice using rng(1, sides)
function abcd.evald(formula_or_ast, rng)
	local ast = ensure_ast(formula_or_ast)
	local roll_fn = resolve_rng(rng)
	local all_rolls = {}

	local function resolve_param(p)
		if type(p) == "number" then
			return math.floor(p)
		elseif type(p) == "table" then
			local v, _ = eval_node(p)
			if type(v) ~= "number" then
				error("abcd: dice parameter must evaluate to a number")
			end
			return math.floor(v)
		end
		error("abcd: invalid dice parameter")
	end

	function eval_node(node)
		local t = node.type
		if t == "Literal" then
			return node.value, tostring(node.value)
		elseif t == "SumDice" then
			local count = resolve_param(node.count)
			local sides = resolve_param(node.sides)
			if count < 0 or count > MAX_DICE_COUNT then
				error("abcd: dice count out of range")
			end
			if sides < 1 or sides > MAX_DICE_SIDES then
				error("abcd: dice sides out of range")
			end
			local sum = 0
			local dice_strs = {}
			for _ = 1, count do
				local r = roll_fn(1, sides)
				table.insert(all_rolls, r)
				sum += r
				table.insert(dice_strs, tostring(r))
			end
			return sum, tostring(sum) .. "[" .. table.concat(dice_strs, ",") .. "]"
		elseif t == "EachDice" then
			local count = resolve_param(node.count)
			local sides = resolve_param(node.sides)
			if count < 0 or count > MAX_DICE_COUNT then
				error("abcd: dice count out of range")
			end
			if sides < 1 or sides > MAX_DICE_SIDES then
				error("abcd: dice sides out of range")
			end
			local dice = {}
			local dice_strs = {}
			for _ = 1, count do
				local r = roll_fn(1, sides)
				table.insert(all_rolls, r)
				table.insert(dice, r)
				table.insert(dice_strs, tostring(r))
			end
			return dice, table.concat(dice_strs, ",")
		elseif t == "TallyDice" then
			local count = resolve_param(node.count)
			local sides = resolve_param(node.sides)
			if count < 0 or count > MAX_DICE_COUNT then
				error("abcd: dice count out of range")
			end
			if sides < 1 or sides > MAX_DICE_SIDES then
				error("abcd: dice sides out of range")
			end
			local tally = {}
			if sides <= 20 then
				for face = 1, sides do
					tally[face] = 0
				end
			end
			local dice_strs = {}
			for _ = 1, count do
				local r = roll_fn(1, sides)
				table.insert(all_rolls, r)
				tally[r] = (tally[r] or 0) + 1
				table.insert(dice_strs, tostring(r))
			end
			local parts = {}
			if sides <= 12 then
				for face = 1, sides do
					table.insert(parts, tostring(face) .. ":" .. tostring(tally[face] or 0))
				end
			else
				local keys = {}
				for k, v in pairs(tally) do
					if v > 0 then
						table.insert(keys, k)
					end
				end
				table.sort(keys)
				for _, k in ipairs(keys) do
					table.insert(parts, tostring(k) .. ":" .. tostring(tally[k]))
				end
			end
			return tally, "[" .. table.concat(dice_strs, ",") .. "] {" .. table.concat(parts, ", ") .. "}"
		elseif t == "Choice" then
			local items = node.items
			if type(items) ~= "table" or #items == 0 then
				error("abcd: Choice requires non-empty items")
			end
			local count = node.count or 1
			if type(count) == "table" then
				count = resolve_param(count)
			end
			if count < 1 then
				error("abcd: Choice count must be >= 1")
			end
			if count == 1 then
				local idx = roll_fn(1, #items)
				table.insert(all_rolls, idx)
				local chosen = items[idx]
				return chosen, chosen
			end
			local pool = {}
			for i, item in ipairs(items) do
				pool[i] = item
			end
			local selected = {}
			for _ = 1, count do
				if #pool == 0 then
					for i, item in ipairs(items) do
						pool[i] = item
					end
				end
				local idx = roll_fn(1, #pool)
				table.insert(all_rolls, idx)
				table.insert(selected, pool[idx])
				table.remove(pool, idx)
			end
			return selected, table.concat(selected, ", ")
		elseif t == "Neg" then
			local v, txt = eval_node(node.expr)
			if type(v) ~= "number" then
				error("abcd: unary '-' requires a number")
			end
			return -v, "-" .. txt
		elseif t == "Not" then
			-- Handle !(3B6=1) as negated each-dice check if inner is Eq on EachDice
			if node.expr.type == "Eq" and node.expr.left.type == "EachDice" then
				local dice, dtxt = eval_node(node.expr.left)
				local target, ttxt = eval_node(node.expr.right)
				local successes = 0
				for _, r in ipairs(dice) do
					if r ~= target then
						successes += 1
					end
				end
				return successes, dtxt .. " (!=" .. ttxt .. ") ＞ 成功数" .. tostring(successes)
			end
			local v, txt = eval_node(node.expr)
			return not to_bool(v), "!" .. txt
		elseif t == "Add" then
			local lv, ltxt = eval_node(node.left)
			local rv, rtxt = eval_node(node.right)
			if type(lv) ~= "number" or type(rv) ~= "number" then
				error("abcd: '+' requires numbers")
			end
			local sum = lv + rv
			if node.right.type == "Neg" then
				return sum, ltxt .. rtxt
			end
			return sum, ltxt .. "+" .. rtxt
		elseif t == "Mul" then
			local lv, ltxt = eval_node(node.left)
			local rv, rtxt = eval_node(node.right)
			if type(lv) ~= "number" or type(rv) ~= "number" then
				error("abcd: '*' requires numbers")
			end
			return lv * rv, ltxt .. "*" .. rtxt
		elseif t == "Div" then
			local lv, ltxt = eval_node(node.left)
			local rv, rtxt = eval_node(node.right)
			if type(lv) ~= "number" or type(rv) ~= "number" then
				error("abcd: '/' requires numbers")
			end
			if rv == 0 then
				error("abcd: division by zero")
			end
			return math.floor(lv / rv), ltxt .. "/" .. rtxt
		elseif t == "Eq" or t == "Greater" or t == "GreaterEq" or t == "Less" or t == "LessEq" then
			if node.left.type == "EachDice" then
				local dice, dtxt = eval_node(node.left)
				local target, ttxt = eval_node(node.right)
				if type(target) ~= "number" then
					error("abcd: EachDice comparison target must be a number")
				end
				local successes = 0
				for _, r in ipairs(dice) do
					if compare_op(t, r, target) then
						successes += 1
					end
				end
				return successes, dtxt .. " (" .. op_symbol(t) .. ttxt .. ") ＞ 成功数" .. tostring(successes)
			end
			local lv, ltxt = eval_node(node.left)
			local rv, rtxt = eval_node(node.right)
			local ok = compare_op(t, lv, rv)
			local label = if ok then "成功" else "失敗"
			return ok, ltxt .. op_symbol(t) .. rtxt .. " ＞ " .. label
		end
		error("abcd: unknown AST node type '" .. tostring(t) .. "'")
	end

	local val, txt = eval_node(ast)
	if type(val) == "number" and (ast.type == "Add" or ast.type == "Mul" or ast.type == "Div" or ast.type == "Neg") then
		txt = txt .. " ＞ " .. tostring(val)
	end

	return {
		value = val,
		rolls = all_rolls,
		text = txt,
		ast = ast,
	}
end

-- Evaluate formula/AST with dice, returning boolean value
function abcd.evalb(formula_or_ast, rng)
	local res = abcd.evald(formula_or_ast, rng)
	return {
		value = to_bool(res.value),
		rolls = res.rolls,
		text = res.text,
		ast = res.ast,
	}
end

return abcd
