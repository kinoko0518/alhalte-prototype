-- Comprehensive Luau test suite for jargon/lib and jargon/official

local generast = require("../lib/generast")
local abcd = require("../lib/abcd")
local frozen_roll = require("../../web/alhalte-argenterie/public/jargon/official/frozen_roll")
local coc6 = require("../../web/alhalte-argenterie/public/jargon/official/coc6")
local coc7 = require("../../web/alhalte-argenterie/public/jargon/official/coc7")
local emoklore = require("../../web/alhalte-argenterie/public/jargon/official/emoklore")
local cccl = require("../../web/alhalte-argenterie/public/jargon/official/cccl")
local aozora = require("../../web/alhalte-argenterie/public/jargon/official/aozora")

local passed = 0
local failed = 0

local function test(name, fn)
	local ok, err = pcall(fn)
	if ok then
		passed += 1
		print("PASS: " .. name)
	else
		failed += 1
		print("FAIL: " .. name .. " -> " .. tostring(err))
	end
end

local function assert_eq(actual, expected, msg)
	if actual ~= expected then
		error((msg or "assert_eq") .. ": expected " .. tostring(expected) .. ", got " .. tostring(actual))
	end
end

local function assert_true(cond, msg)
	if not cond then
		error(msg or "expected truthy condition")
	end
end

local function make_mock_ctx(opts)
	opts = opts or {}
	local world = opts.world or {}
	local denied = opts.denied or {}
	local deltas = {}
	local attributes = {}
	local roll_idx = 0
	local rolls = opts.rolls or {}

	local ctx = {}
	function ctx.read(k)
		if deltas[k] ~= nil then
			return deltas[k], "ok"
		end
		if denied[k] then
			return nil, "denied"
		end
		if world[k] ~= nil then
			return world[k], "ok"
		end
		return nil, "missing"
	end
	function ctx.delta(k, v)
		deltas[k] = v
	end
	function ctx.attribute(k, v)
		attributes[k] = v
	end
	function ctx.random(a, b, salt)
		if opts.on_random then
			opts.on_random(a, b, salt)
		end
		if #rolls > 0 then
			roll_idx += 1
			local v = rolls[((roll_idx - 1) % #rolls) + 1]
			if v < a then
				v = a
			end
			if v > b then
				v = b
			end
			return v
		end
		return a
	end
	ctx.deltas = deltas
	ctx.attributes = attributes
	return ctx
end

-- =========================================================
-- 1. generast tests (spec: jargon/lib/generast.luau)
-- =========================================================
test("generast: all 13 constructors match orfevre::carte::GenerastNode schema", function()
	local n1 = generast.Text("hello")
	assert_eq(n1.type, "Text")
	assert_eq(n1.text, "hello")

	local n2 = generast.Bold({ n1 })
	assert_eq(n2.type, "Bold")
	assert_eq(#n2.children, 1)

	local n3 = generast.Italic({ n1 })
	assert_eq(n3.type, "Italic")

	local n4 = generast.Size(1.5, { n1 })
	assert_eq(n4.type, "Size")
	assert_eq(n4.scale, 1.5)

	local n5 = generast.TextColor(0xff0000ff, { n1 })
	assert_eq(n5.type, "TextColor")
	assert_eq(n5.rgba, 0xff0000ff)

	local n6 = generast.Ruby("かんじ", { generast.Text("漢字") })
	assert_eq(n6.type, "Ruby")
	assert_eq(n6.ruby, "かんじ")

	local n7 = generast.Boten({ n1 })
	assert_eq(n7.type, "Boten")

	local n8 = generast.Bosen({ n1 })
	assert_eq(n8.type, "Bosen")

	local n9 = generast.Indent(2, { n1 })
	assert_eq(n9.type, "Indent")
	assert_eq(n9.count, 2)

	local n10 = generast.LowFlying(1, { n1 })
	assert_eq(n10.type, "LowFlying")
	assert_eq(n10.count, 1)

	local n11 = generast.Wrap(40, { n1 })
	assert_eq(n11.type, "Wrap")
	assert_eq(n11.count, 40)

	local n12 = generast.Pill(0x787878ff, { n1 })
	assert_eq(n12.type, "Pill")
	assert_eq(n12.rgba, 0x787878ff)

	local n13 = generast.Freeze({ n1 })
	assert_eq(n13.type, "Freeze")
end)

test("generast: walk transforms Text outside Freeze and skips Freeze descendants", function()
	local ast = {
		generast.Bold({ generast.Text("abc") }),
		generast.Freeze({ generast.Bold({ generast.Text("keep_me") }) }),
		generast.Text("xyz"),
	}
	local walked = generast.walk(ast, function(txt)
		return generast.Text(string.upper(txt))
	end)
	assert_eq(walked[1].children[1].text, "ABC")
	assert_eq(walked[2].children[1].children[1].text, "keep_me")
	assert_eq(walked[3].text, "XYZ")
end)

-- =========================================================
-- 2. abcd tests (spec: jargon/lib/abcd.luau)
-- =========================================================
test("abcd: all 15 DiceAST constructors", function()
	assert_eq(abcd.Literal(42).type, "Literal")
	assert_eq(abcd.SumDice(2, 6).type, "SumDice")
	assert_eq(abcd.EachDice(3, 6).type, "EachDice")
	assert_eq(abcd.TallyDice(4, 6).type, "TallyDice")
	assert_eq(abcd.Choice({ "A", "B" }, 1).type, "Choice")
	assert_eq(abcd.Add(abcd.Literal(1), abcd.Literal(2)).type, "Add")
	assert_eq(abcd.Mul(abcd.Literal(2), abcd.Literal(3)).type, "Mul")
	assert_eq(abcd.Div(abcd.Literal(6), abcd.Literal(2)).type, "Div")
	assert_eq(abcd.Neg(abcd.Literal(5)).type, "Neg")
	assert_eq(abcd.Eq(abcd.Literal(1), abcd.Literal(1)).type, "Eq")
	assert_eq(abcd.Not(abcd.Literal(0)).type, "Not")
	assert_eq(abcd.Greater(abcd.Literal(3), abcd.Literal(2)).type, "Greater")
	assert_eq(abcd.GreaterEq(abcd.Literal(3), abcd.Literal(3)).type, "GreaterEq")
	assert_eq(abcd.Less(abcd.Literal(1), abcd.Literal(2)).type, "Less")
	assert_eq(abcd.LessEq(abcd.Literal(2), abcd.Literal(2)).type, "LessEq")
end)

test("abcd: eval (integer) and evalf (float) without dice", function()
	assert_eq(abcd.eval("2 + 3 * 4"), 14)
	assert_eq(abcd.eval("(2 + 3) * 4"), 20)
	assert_eq(abcd.eval("7 / 2"), 3)
	assert_eq(abcd.eval("-5 + 12"), 7)
	assert_eq(abcd.eval("10 - 3 - 2"), 5)

	assert_eq(abcd.evalf("7 / 2"), 3.5)
	assert_eq(abcd.evalf("1 / 4 + 0.5"), 0.75)

	local ok_dice = pcall(abcd.eval, "2D6+1")
	assert_eq(ok_dice, false, "eval must reject dice")
	local ok_dice_f = pcall(abcd.evalf, "1D6")
	assert_eq(ok_dice_f, false, "evalf must reject dice")
end)

test("abcd: evald SumDice, EachDice, TallyDice, Choice", function()
	local seq = { 3, 5, 2 }
	local i = 0
	local function rng(a, b)
		i += 1
		local v = seq[((i - 1) % #seq) + 1]
		return math.max(a, math.min(b, v))
	end

	local r1 = abcd.evald("2D6+4", rng)
	assert_eq(r1.value, 12) -- 3 + 5 + 4
	assert_eq(#r1.rolls, 2)
	assert_eq(r1.rolls[1], 3)
	assert_eq(r1.rolls[2], 5)
	assert_eq(r1.ast.type, "Add")

	i = 0
	local r2 = abcd.evald("3B6", rng)
	assert_eq(#r2.rolls, 3)
	assert_eq(r2.rolls[1], 3)
	assert_eq(r2.rolls[2], 5)
	assert_eq(r2.rolls[3], 2)

	i = 0
	local r3 = abcd.evald("3B6>=3", rng)
	assert_eq(r3.value, 2) -- 3 and 5 are >= 3

	i = 0
	local r4 = abcd.evald("3TZ6", rng)
	assert_eq(r4.value[3], 1)
	assert_eq(r4.value[5], 1)
	assert_eq(r4.value[2], 1)
	assert_eq(r4.value[1], 0)

	local r5 = abcd.evald("choice(A, B, C)", function(_a, _b)
		return 2
	end)
	assert_eq(r5.value, "B")

	local r6 = abcd.evald("choice2(X, Y, Z)", function(_a, _b)
		return 1
	end)
	assert_eq(#r6.value, 2)
	assert_eq(r6.value[1], "X")
	assert_eq(r6.value[2], "Y")
end)

test("abcd: evalb comparisons and Not", function()
	local b1 = abcd.evalb("2D6>=7", function()
		return 4
	end)
	assert_eq(b1.value, true)

	local b2 = abcd.evalb("1D6=1", function()
		return 3
	end)
	assert_eq(b2.value, false)

	local b3 = abcd.evalb("!(1=2)")
	assert_eq(b3.value, true)

	local b4 = abcd.evalb("3<5")
	assert_eq(b4.value, true)

	local b5 = abcd.evalb("5<=5")
	assert_eq(b5.value, true)

	local b6 = abcd.evalb("6>5")
	assert_eq(b6.value, true)
end)

-- =========================================================
-- 3. coc6 tests (spec: jargon/official/coc6.luau)
-- =========================================================
test("coc6: declare returns expected keys", function()
	local keys = coc6.declare("CC<=50 【目星】")
	assert_eq(#keys, 3)
	assert_eq(keys[3], "me.secret.pepper")
	assert_eq(#coc6.declare("普通の会話"), 0)
end)

test("coc6: all 5 judgements + staging.diceroll attribute", function()
	local cases = {
		{ cmd = "CCB<=50 【目星】", roll = 1, expected = "決定的成功" },
		{ cmd = "CCB<=50 【目星】", roll = 8, expected = "スペシャル" },
		{ cmd = "1D100<=50 【聞き耳】", roll = 40, expected = "成功" },
		{ cmd = "CC<=50", roll = 75, expected = "失敗" },
		{ cmd = "CCB<=50", roll = 98, expected = "致命的失敗" },
	}
	for _, c in ipairs(cases) do
		local ctx = make_mock_ctx({ rolls = { c.roll } })
		local out = coc6.run({ generast.Text(c.cmd) }, ctx)
		assert_eq(ctx.attributes["staging.diceroll"], "diceroll")
		assert_eq(out[1].type, "Freeze")
		local txt = generast.to_plain_text(out)
		assert_true(string.find(txt, c.expected, 1, true) ~= nil, "missing judgement " .. c.expected .. " in " .. txt)
	end
end)

test("coc6: secret roll SCCB denied vs ok", function()
	local ctx_denied = make_mock_ctx({
		denied = { ["me.secret.pepper"] = true },
		rolls = { 1 },
	})
	local out_denied = coc6.run({ generast.Text("SCCB<=60 【心理学】") }, ctx_denied)
	assert_eq(out_denied[1].type, "Freeze")
	assert_eq(out_denied[1].children[1].type, "Pill")
	assert_eq(out_denied[1].children[1].rgba, 0x787878ff)
	assert_eq(out_denied[1].children[1].children[1].text, "シークレットダイス")
	assert_eq(ctx_denied.attributes["staging.diceroll"], "diceroll")

	local saw_salt = nil
	local ctx_ok = make_mock_ctx({
		world = { ["me.secret.pepper"] = "secret-pepper-123" },
		rolls = { 12 },
		on_random = function(_a, _b, salt)
			saw_salt = salt
		end,
	})
	local out_ok = coc6.run({ generast.Text("SCCB<=60 【心理学】") }, ctx_ok)
	assert_eq(saw_salt, "secret-pepper-123")
	local txt = generast.to_plain_text(out_ok)
	assert_true(string.find(txt, "スペシャル", 1, true) ~= nil, txt)
end)

-- =========================================================
-- 4. coc7 tests (spec: jargon/official/coc7.luau)
-- =========================================================
test("coc7: all 6 judgements", function()
	local cases = {
		{ cmd = "CC<=60 【目星】", roll = 1, expected = "クリティカル" },
		{ cmd = "CC<=60", roll = 12, expected = "イクストリーム成功" },
		{ cmd = "CC<=60", roll = 30, expected = "ハード成功" },
		{ cmd = "CC<=60", roll = 55, expected = "レギュラー成功" },
		{ cmd = "CC<=60", roll = 80, expected = "失敗" },
		{ cmd = "CC<=40", roll = 96, expected = "ファンブル" },
		{ cmd = "CC<=60", roll = 100, expected = "ファンブル" },
	}
	for _, c in ipairs(cases) do
		local ctx = make_mock_ctx({ rolls = { c.roll } })
		local out = coc7.run({ generast.Text(c.cmd) }, ctx)
		assert_eq(ctx.attributes["staging.diceroll"], "diceroll")
		local txt = generast.to_plain_text(out)
		assert_true(string.find(txt, c.expected, 1, true) ~= nil, "expected " .. c.expected .. " got " .. txt)
	end
end)

test("coc7: bonus and penalty dice (CCB/CCB1/CCB2/CCP/CC+1/CC-1) and secret SCC*", function()
	-- Bonus: ones = 5%10 = 5; tens = (8-1)=7 -> 75, (2-1)=1 -> 15; min = 15 -> ハード成功 (target 50)
	local ctx_b = make_mock_ctx({ rolls = { 5, 8, 2 } })
	local out_b = coc7.run({ generast.Text("CCB1<=50 【回避】") }, ctx_b)
	local txt_b = generast.to_plain_text(out_b)
	assert_true(
		string.find(txt_b, "CCB1<=50 【回避】 (1D100<=50) ボーナス・ペナルティダイス[1] ＞ 75, 15 ＞ 15 ＞ ハード成功", 1, true)
			~= nil,
		txt_b
	)

	-- Penalty: ones = 5%10 = 5; tens = (2-1)=1 -> 15, (9-1)=8 -> 85; max = 85 -> 失敗
	local ctx_p = make_mock_ctx({ rolls = { 5, 2, 9 } })
	local out_p = coc7.run({ generast.Text("CC-1<=50") }, ctx_p)
	local txt_p = generast.to_plain_text(out_p)
	assert_true(
		string.find(txt_p, "CC-1<=50 (1D100<=50) ボーナス・ペナルティダイス[-1] ＞ 15, 85 ＞ 85 ＞ 失敗", 1, true)
			~= nil,
		txt_p
	)

	-- Secret denied
	local ctx_d = make_mock_ctx({ denied = { ["me.secret.pepper"] = true } })
	local out_d = coc7.run({ generast.Text("SCCB2<=70") }, ctx_d)
	assert_eq(out_d[1].type, "Freeze")
	assert_eq(out_d[1].children[1].type, "Pill")
	assert_eq(out_d[1].children[1].children[1].text, "シークレットダイス")
end)

-- =========================================================
-- 5. emoklore tests (spec: jargon/official/emoklore.luau)
-- =========================================================
test("emoklore: scoring and all 7 degrees + secret s{N}DM", function()
	local cases = {
		{ cmd = "2DM<=5 〈観察眼〉", rolls = { 10, 10 }, expected = "ファンブル", score = "-2" },
		{ cmd = "2DM<=5", rolls = { 6, 7 }, expected = "失敗", score = "0" },
		{ cmd = "2DM<=5", rolls = { 3, 8 }, expected = "シングル", score = "1" },
		{ cmd = "2DM<=5", rolls = { 1, 9 }, expected = "ダブル", score = "2" },
		{ cmd = "2DM<=5", rolls = { 1, 4 }, expected = "トリプル", score = "3" },
		{ cmd = "3DM<=5", rolls = { 1, 1, 2 }, expected = "ミラクル", score = "5" },
		{ cmd = "5DM<=5", rolls = { 1, 1, 1, 1, 1 }, expected = "カタストロフ", score = "10" },
	}
	for _, c in ipairs(cases) do
		local ctx = make_mock_ctx({ rolls = c.rolls })
		local out = emoklore.run({ generast.Text(c.cmd) }, ctx)
		assert_eq(ctx.attributes["staging.diceroll"], "diceroll")
		local txt = generast.to_plain_text(out)
		assert_true(string.find(txt, c.expected, 1, true) ~= nil, "expected " .. c.expected .. " got " .. txt)
		assert_true(string.find(txt, "成功値" .. c.score, 1, true) ~= nil, "expected score " .. c.score .. " got " .. txt)
	end

	-- Secret denied
	local ctx_d = make_mock_ctx({ denied = { ["me.secret.pepper"] = true } })
	local out_d = emoklore.run({ generast.Text("s3DM<=6 【調査】") }, ctx_d)
	assert_eq(out_d[1].type, "Freeze")
	assert_eq(out_d[1].children[1].children[1].text, "シークレットダイス")
end)

-- =========================================================
-- 6. cccl tests (spec: jargon/official/cccl.luau)
-- =========================================================
test("cccl: status mutations and delta propagation to subsequent read", function()
	local ctx = make_mock_ctx({
		world = {
			["me.status.HP-current"] = 12,
			["me.status.SAN-current"] = 60,
		},
		rolls = { 4 },
	})

	local decl = cccl.declare(":HP-3\n:SAN-1D6")
	assert_eq(#decl, 2)
	assert_eq(decl[1], "me.status.HP-current")
	assert_eq(decl[2], "me.status.SAN-current")

	local out1 = cccl.run({ generast.Text(":HP-3\n:HP+2\n:SAN-1D6") }, ctx)
	assert_eq(ctx.deltas["me.status.HP-current"], 11) -- 12 - 3 + 2 = 11
	assert_eq(ctx.deltas["me.status.SAN-current"], 56) -- 60 - 4 = 56
	assert_eq(ctx.attributes["staging.diceroll"], "diceroll")
	local txt1 = generast.to_plain_text(out1)
	assert_true(string.find(txt1, "12 → 9", 1, true) ~= nil, txt1)
	assert_true(string.find(txt1, "9 → 11", 1, true) ~= nil, txt1)

	-- :HP=10 assignment
	local out2 = cccl.run({ generast.Text(":HP=10") }, ctx)
	assert_eq(ctx.deltas["me.status.HP-current"], 10)
	local txt2 = generast.to_plain_text(out2)
	assert_true(string.find(txt2, "11 → 10", 1, true) ~= nil, txt2)
end)

test("cccl: generic dice rolls 1D6, 2D6+3, 3B6, choice(A,B,C)", function()
	local ctx = make_mock_ctx({ rolls = { 2, 5, 1 } })
	local out = cccl.run({ generast.Text("2D6+3 攻撃") }, ctx)
	assert_eq(out[1].type, "Freeze")
	assert_eq(ctx.attributes["staging.diceroll"], "diceroll")
	local txt = generast.to_plain_text(out)
	assert_true(string.find(txt, "2D6+3 攻撃 (2D6+3) ＞ 7[2,5]+3 ＞ 10", 1, true) ~= nil, txt)

	local ctx_c = make_mock_ctx({ rolls = { 3 } })
	local out_c = cccl.run({ generast.Text("choice(A, B, C)") }, ctx_c)
	local txt_c = generast.to_plain_text(out_c)
	assert_true(string.find(txt_c, "choice(A, B, C) (choice(A, B, C)) ＞ C", 1, true) ~= nil, txt_c)

	-- Non-dice prose should remain untouched
	local out_plain = cccl.run({ generast.Text("普通の会話 100円") }, ctx)
	assert_eq(out_plain[1].type, "Text")
	assert_eq(out_plain[1].text, "普通の会話 100円")
end)

-- =========================================================
-- 7. aozora tests (spec: jargon/official/aozora.luau)
-- =========================================================
test("aozora: Boten, explicit bar Ruby, Kanji run Ruby, and Freeze preservation", function()
	local ast = {
		generast.Text("《《傍点》》と｜東京タワー《とうきょうたわー》と漢字《かんじ》だよ"),
		generast.Freeze({ generast.Text("漢字《そのまま》") }),
	}
	local out = aozora.run(ast, {})
	assert_eq(out[1].type, "Boten")
	assert_eq(out[1].children[1].text, "傍点")
	assert_eq(out[2].type, "Text")
	assert_eq(out[2].text, "と")
	assert_eq(out[3].type, "Ruby")
	assert_eq(out[3].ruby, "とうきょうたわー")
	assert_eq(out[3].children[1].text, "東京タワー")
	assert_eq(out[4].type, "Text")
	assert_eq(out[4].text, "と")
	assert_eq(out[5].type, "Ruby")
	assert_eq(out[5].ruby, "かんじ")
	assert_eq(out[5].children[1].text, "漢字")
	assert_eq(out[6].type, "Text")
	assert_eq(out[6].text, "だよ")
	-- Freeze descendant must NOT be transformed by aozora
	assert_eq(out[7].type, "Freeze")
	assert_eq(out[7].children[1].type, "Text")
	assert_eq(out[7].children[1].text, "漢字《そのまま》")

	-- Non-Kanji before 《》 without ｜ must NOT become Ruby
	local non_kanji = aozora.run({ generast.Text("ひらがな《ふりがな》") }, {})
	assert_eq(non_kanji[1].type, "Text")
	assert_eq(non_kanji[1].text, "ひらがな《ふりがな》")
end)

test("edge cases: abcd TallyDice>12, EachDice <, Neg, Div, coc7 00->100, emoklore 10 with target>=10", function()
	-- TallyDice with >12 sides
	local t20 = abcd.evald("2TZ20", function()
		return 17
	end)
	assert_eq(t20.value[17], 2)

	-- EachDice with < and ==
	local seq = { 1, 4, 6 }
	local idx = 0
	local function seq_rng()
		idx += 1
		return seq[idx]
	end
	local ed = abcd.evald("3B6<5", seq_rng)
	assert_eq(ed.value, 2)

	-- Direct AST evaluation for Neg and Div
	local div_ast = abcd.Div(abcd.Neg(abcd.Literal(9)), abcd.Literal(2))
	assert_eq(abcd.evalf(div_ast), -4.5)

	-- CoC7 00 + 0 -> 100 fumble
	local ctx7 = make_mock_ctx({ rolls = { 10, 1, 1 } }) -- ones=10%10=0, tens=(1-1)=0 -> 100
	local out7 = coc7.run({ generast.Text("CCB1<=50") }, ctx7)
	local txt7 = generast.to_plain_text(out7)
	assert_true(string.find(txt7, "100", 1, true) ~= nil, txt7)
	assert_true(string.find(txt7, "ファンブル", 1, true) ~= nil, txt7)

	-- Emoklore: 10 is still -1 even if target >= 10
	local ctxe = make_mock_ctx({ rolls = { 10 } })
	local oute = emoklore.run({ generast.Text("1DM<=10") }, ctxe)
	local txte = generast.to_plain_text(oute)
	assert_true(string.find(txte, "ファンブル", 1, true) ~= nil, txte)
end)

test("pipeline: coc6 followed by aozora preserves coc6 Freeze", function()
	local ctx = make_mock_ctx({ rolls = { 25 } })
	local ast = { generast.Text("CC<=50 【目星】\nそして闇《やみ》が迫る") }
	ast = coc6.run(ast, ctx)
	ast = aozora.run(ast, ctx)
	assert_eq(ast[1].type, "Freeze")
	local found_ruby = false
	for _, n in ipairs(ast) do
		if n.type == "Ruby" and n.ruby == "やみ" and n.children[1].text == "闇" then
			found_ruby = true
		end
	end
	assert_true(found_ruby, "expected aozora Ruby on second line")
end)

test("abcd & official jargons: {STAT} reference syntax in eval, evald, cccl, coc6, coc7, emoklore", function()
	-- Direct abcd Ref parse, refs(), eval, evald
	local ast = abcd.parse("{SAN} - 10")
	assert_eq(abcd.has_dice(ast), false)
	local refs = abcd.refs(ast)
	assert_eq(#refs, 1)
	assert_eq(refs[1], "SAN")
	assert_eq(abcd.eval(ast, { SAN = 65 }), 55)
	assert_eq(abcd.eval("｛DEX｝*5", { DEX = 12 }), 60)

	-- Dice with parameter formula (e.g. DB = "+1d4") and dice count from Ref
	local rng_seq = { 2, 3 }
	local r_idx = 0
	local function rng()
		r_idx += 1
		return rng_seq[r_idx] or 1
	end
	local dmg = abcd.evald("1d3+{DB}", rng, { DB = "+1d4" })
	assert_eq(dmg.value, 5)
	assert_eq(#dmg.rolls, 2)

	-- CoC6 declare & run with {SAN}
	local decl6 = coc6.declare("CCB<={SAN} 【SANチェック】")
	assert_true(#decl6 > 0, "coc6.declare must recognize {SAN}")
	local ctx6 = make_mock_ctx({
		world = { ["me.status.SAN-current"] = 60 },
		rolls = { 42 },
	})
	local out6 = coc6.run({ generast.Text("CCB<={SAN} 【SANチェック】") }, ctx6)
	local txt6 = generast.to_plain_text(out6)
	assert_true(string.find(txt6, "CCB<={SAN} 【SANチェック】 (1D100<=60) ＞ 42 ＞ 成功", 1, true) ~= nil, txt6)
	assert_eq(out6[1].children[1].type, "Text")
	assert_eq(out6[1].children[1].text, "CCB<={SAN} 【SANチェック】 ")
	assert_eq(out6[1].children[2].type, "TextColor")
	assert_eq(out6[1].children[2].rgba, 0x2196f3ff)
	assert_eq(out6[1].children[2].children[1].text, "(1D100<=60) ＞ 42 ＞ 成功")

	-- CoC7 with {DEX}*5
	local ctx7 = make_mock_ctx({
		world = { ["me.parameter.DEX"] = 14 },
		rolls = { 30 },
	})
	local out7 = coc7.run({ generast.Text("CC<={DEX}*5 【DEX】") }, ctx7)
	local txt7 = generast.to_plain_text(out7)
	assert_true(string.find(txt7, "CC<={DEX}*5 【DEX】 (1D100<=70) ＞ 30 ＞ ハード成功", 1, true) ~= nil, txt7)

	-- Emoklore with {知覚}
	local ctxe = make_mock_ctx({
		world = { ["me.parameter.知覚"] = 6 },
		rolls = { 4, 8 },
	})
	local oute = emoklore.run({ generast.Text("2DM<={知覚} 〈知覚〉") }, ctxe)
	local txte = generast.to_plain_text(oute)
	assert_true(string.find(txte, "2DM<={知覚} 〈知覚〉 (2DM<=6) ＞ [4, 8] ＞ 成功値1 ＞ シングル", 1, true) ~= nil, txte)

	-- cccl status mutation referencing another stat/parameter & generic dice with {DB}
	local decl_c = cccl.declare(":HP-{DMG}\n1d6+{DB}")
	local has_hp, has_dmg, has_db = false, false, false
	for _, k in ipairs(decl_c) do
		if k == "me.status.HP-current" then
			has_hp = true
		elseif k == "me.parameter.DMG" then
			has_dmg = true
		elseif k == "me.parameter.DB" then
			has_db = true
		end
	end
	assert_true(has_hp and has_dmg and has_db, "cccl.declare must declare referenced stats/params")

	local ctx_c = make_mock_ctx({
		world = {
			["me.status.HP-current"] = 12,
			["me.parameter.DMG"] = 3,
			["me.parameter.DB"] = "1d4",
		},
		rolls = { 5, 2 },
	})
	local out_c = cccl.run({ generast.Text(":HP-{DMG}\n1d6+{DB}") }, ctx_c)
	local txt_c = generast.to_plain_text(out_c)
	assert_true(string.find(txt_c, ":HP-{DMG} (3) ＞ HP: 12 → 9", 1, true) ~= nil, txt_c)
	assert_eq(ctx_c.deltas["me.status.HP-current"], 9)
	assert_true(string.find(txt_c, "1d6+{DB} (1D6+1D4) ＞ 5[5]+2[2] ＞ 7", 1, true) ~= nil, txt_c)

	-- Denied status reference renders denied pill in coc6
	local ctx_denied = make_mock_ctx({
		denied = { ["me.status.SAN-current"] = true },
		rolls = { 10 },
	})
	local out_denied = coc6.run({ generast.Text("CCB<={SAN}") }, ctx_denied)
	assert_true(string.find(generast.to_plain_text(out_denied), "ステータス非公開", 1, true) ~= nil)
end)

print(string.format("\nSummary: %d passed, %d failed", passed, failed))
if failed > 0 then
	error("Some tests failed")
end
