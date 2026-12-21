import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import createJargonModule from "./dist/jargon.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const officialDir = path.resolve(__dirname, "../official");

function loadOfficial(name) {
  return {
    name,
    code: fs.readFileSync(path.join(officialDir, `${name}.luau`), "utf8"),
  };
}

const Module = await createJargonModule();

function callWasmFn(fn, reqObj) {
  const json = JSON.stringify(reqObj);
  const len = Module.lengthBytesUTF8(json) + 1;
  const ptr = Module._malloc(len);
  try {
    Module.stringToUTF8(json, ptr, len);
    const outPtr = fn(ptr);
    const outStr = Module.UTF8ToString(outPtr);
    return JSON.parse(outStr);
  } finally {
    Module._free(ptr);
  }
}

const jargonDeclare = (req) => callWasmFn(Module._jargon_declare, req);
const jargonExecute = (req) => callWasmFn(Module._jargon_execute, req);
const jargonExecuteBatch = (req) => callWasmFn(Module._jargon_execute_batch, req);

const coc6 = loadOfficial("coc6");
const coc7 = loadOfficial("coc7");
const emoklore = loadOfficial("emoklore");
const cccl = loadOfficial("cccl");
const aozora = loadOfficial("aozora");

// 1. Test jargon_declare
{
  const res = jargonDeclare({
    scripts: [coc6, aozora],
    input: "CCB<=60 【目星】\n漢字《かんじ》",
  });
  assert.equal(res.ok, true, res.error);
  assert.ok(res.keys.includes("me.secret.pepper"));
  assert.ok(res.keys.includes("me.status.*"));

  const res2 = jargonDeclare({
    scripts: [cccl],
    input: ":HP-3\n:SAN-1D6\n:HP.max-1",
  });
  assert.equal(res2.ok, true, res2.error);
  assert.deepEqual(res2.keys, ["me.status.HP.value", "me.status.SAN.value", "me.status.HP.max"]);
  console.log("PASS: wasm jargon_declare");
}

// 2. Test pipeline execution & determinism
{
  const req = {
    scripts: [coc6, aozora],
    input: "CCB<=65 【目星】\nそして闇《やみ》と《《恐怖》》が迫る",
    entropy: "0123456789abcdef0123456789abcdef",
  };
  const r1 = jargonExecute(req);
  const r2 = jargonExecute(req);
  assert.equal(r1.ok, true, r1.error);
  assert.deepEqual(r1.ast, r2.ast, "same entropy must produce identical AST");
  assert.equal(r1.attributes["staging.diceroll"], "diceroll");
  assert.equal(r1.ast[0].type, "Freeze");
  assert.ok(
    r1.ast.some((n) => n.type === "Ruby" && n.ruby === "やみ"),
    "expected aozora Ruby node",
  );
  assert.ok(
    r1.ast.some((n) => n.type === "Boten" && n.children[0].text === "恐怖"),
    "expected aozora Boten node",
  );
  console.log("PASS: wasm coc6 + aozora pipeline & determinism");
}

// 3. Test secret roll denied vs ok with pepper separation
{
  const deniedRes = jargonExecute({
    scripts: [coc6],
    input: "SCCB<=60 【心理学】",
    entropy: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    speaker_state_prefix: "0001000200030004",
    denied_keys: ["0001000200030004.secret.pepper"],
  });
  assert.equal(deniedRes.ok, true, deniedRes.error);
  assert.equal(deniedRes.ast[0].type, "Freeze");
  assert.equal(deniedRes.ast[0].children[0].type, "Pill");
  assert.equal(deniedRes.ast[0].children[0].rgba, 0x787878ff);
  assert.equal(deniedRes.ast[0].children[0].children[0].text, "シークレットダイス");

  const okRes1 = jargonExecute({
    scripts: [coc6],
    input: "SCCB<=60 【心理学】",
    entropy: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    speaker_state_prefix: "0001000200030004",
    world: { "0001000200030004.secret.pepper": "pepper-alpha" },
  });
  const okRes2 = jargonExecute({
    scripts: [coc6],
    input: "SCCB<=60 【心理学】",
    entropy: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    speaker_state_prefix: "0001000200030004",
    world: { "0001000200030004.secret.pepper": "pepper-alpha" },
  });
  const okRes3 = jargonExecute({
    scripts: [coc6],
    input: "SCCB<=60 【心理学】",
    entropy: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    speaker_state_prefix: "0001000200030004",
    world: { "0001000200030004.secret.pepper": "pepper-beta" },
  });
  assert.equal(okRes1.ok, true, okRes1.error);
  assert.deepEqual(okRes1.ast, okRes2.ast);
  assert.notEqual(okRes1.ast[0].children[0].text, "シークレットダイス");
  // Different pepper should produce a different random sequence in general
  assert.notDeepEqual(okRes1.ast, okRes3.ast);
  console.log("PASS: wasm secret dice denied vs ok + pepper mixing");
}

// 4. Test cccl status mutations with me. desugaring, .value/.max & read-only delta rejection
{
  const res = jargonExecute({
    scripts: [cccl],
    input: ":HP-3\n:HP+1\n:HP.max-2",
    speaker_state_prefix: "0001000200030004",
    world: {
      "0001000200030004.status.HP.value": 15,
      "0001000200030004.status.HP.max": 20,
    },
  });
  assert.equal(res.ok, true, res.error);
  assert.equal(res.deltas["0001000200030004.status.HP.value"], 13);
  assert.equal(res.deltas["0001000200030004.status.HP.max"], 18);

  // Read-only keys (me.parameter.*, here.*, me.secret.*, no speaker) must throw without mutating deltas
  for (const [label, key, speaker] of [
    ["me.parameter.*", "me.parameter.STR", "0001"],
    ["here.*", "here.bgm", "0001"],
    ["me.secret.*", "me.secret.pepper", "0001"],
    ["no speaker", "me.status.HP.value", undefined],
  ]) {
    const roScript = {
      name: "ro_test",
      code: `
        return {
          name = "ro_test",
          run = function(ast)
            local ok = pcall(function() delta("${key}", 999) end)
            assert(not ok, "expected read-only error")
            local after_val, after_st = read("${key}")
            attribute("after", tostring(after_val) .. ":" .. tostring(after_st))
            -- Now call without pcall to verify hard error propagation
            delta("${key}", 999)
            return ast
          end,
        }
      `,
    };
    const roRes = jargonExecute({
      scripts: [roScript],
      input: "test",
      ...(speaker ? { speaker_state_prefix: speaker } : {}),
      scene_state_prefix: "0002",
      world: { "0001.parameter.STR": 60, "0002.bgm": "town" },
    });
    assert.equal(roRes.ok, false, `expected read-only failure for ${label}`);
    assert.match(roRes.error, /read-only/);
  }
  console.log("PASS: wasm cccl me.status.value/max & read-only delta rejection");
}

// 5. Test custom script using require("abcd") / require("generast"), read statuses, coc7, emoklore
{
  const customScript = {
    name: "custom",
    code: `
      local abcd = require("abcd")
      local generast = require("generast")
      return {
        name = "custom",
        run = function(ast, _ctx)
          local bgm, s1 = read("here.bgm")
          local miss, s2 = read("me.nope")
          local sec, s3 = read("me.secret.key")
          local d = abcd.evald("2D6+1")
          attribute("custom.bgm", bgm .. ":" .. s1 .. ":" .. s2 .. ":" .. s3)
          return { generast.Text(tostring(d.value)) }
        end,
      }
    `,
  };
  const res = jargonExecute({
    scripts: [customScript],
    input: "",
    entropy: "deadbeefdeadbeefdeadbeefdeadbeef",
    speaker_state_prefix: "0001",
    scene_state_prefix: "0002",
    world: { "0002.bgm": "combat.ogg" },
    denied_prefixes: ["0001.secret."],
  });
  assert.equal(res.ok, true, res.error);
  assert.equal(res.attributes["custom.bgm"], "combat.ogg:ok:missing:denied");

  const r7 = jargonExecute({
    scripts: [coc7],
    input: "CCB1<=50 【回避】",
    entropy: "11223344556677889900aabbccddeeff",
  });
  assert.equal(r7.ok, true, r7.error);
  assert.equal(r7.attributes["staging.diceroll"], "diceroll");

  const re = jargonExecute({
    scripts: [emoklore],
    input: "3DM<=5 〈観察眼〉",
    entropy: "11223344556677889900aabbccddeeff",
  });
  assert.equal(re.ok, true, re.error);
  assert.equal(re.attributes["staging.diceroll"], "diceroll");
  console.log("PASS: wasm builtin require, read statuses, coc7, emoklore");
}

// 6. Test step limit / interrupt protection against infinite loops (even wrapped in pcall)
{
  const evil = {
    name: "evil",
    code: `
      return {
        name = "evil",
        run = function(ast)
          while true do
            pcall(function()
              while true do end
            end)
          end
          return ast
        end,
      }
    `,
  };
  const res = jargonExecute({
    scripts: [evil],
    input: "hi",
    step_limit: 2000,
  });
  assert.equal(res.ok, false);
  assert.match(res.error, /step limit/);
  console.log("PASS: wasm execution step limit aborts infinite loop cleanly");
}

// 7. Test jargon_execute_batch (equivalence, state isolation, step-limit recovery)
{
  const items = [
    {
      input: "CCB<=65 【目星】\nそして闇《やみ》",
      entropy: "0123456789abcdef0123456789abcdef",
    },
    {
      input: "SCCB<=60 【心理学】",
      entropy: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      speaker_state_prefix: "0001000200030004",
      denied_keys: ["0001000200030004.secret.pepper"],
    },
    {
      input: "SCCB<=60 【心理学】",
      entropy: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      speaker_state_prefix: "0001000200030004",
      world: { "0001000200030004.secret.pepper": "pepper-alpha" },
    },
    {
      input: ":HP-3\n:HP+1",
      speaker_state_prefix: "0001000200030004",
      world: { "0001000200030004.status.HP.value": 15 },
    },
  ];
  const scripts = [coc6, cccl, aozora];
  const batchRes = jargonExecuteBatch({ scripts, items });
  assert.equal(batchRes.ok, true, batchRes.error);
  assert.equal(batchRes.results.length, items.length);

  for (let i = 0; i < items.length; i++) {
    const single = jargonExecute({ scripts, ...items[i] });
    assert.deepEqual(
      batchRes.results[i],
      single,
      `batch item ${i} must match single jargon_execute exactly`,
    );
  }

  // Step limit error in one item must not corrupt subsequent items in batch
  const flaky = {
    name: "flaky",
    code: `
      return {
        name = "flaky",
        run = function(ast)
          if ast[1] and ast[1].text == "LOOP" then
            while true do end
          end
          return ast
        end,
      }
    `,
  };
  const recovery = jargonExecuteBatch({
    scripts: [flaky],
    items: [
      { input: "ok-before", step_limit: 2000 },
      { input: "LOOP", step_limit: 2000 },
      { input: "ok-after", step_limit: 2000 },
    ],
  });
  assert.equal(recovery.ok, true, recovery.error);
  assert.equal(recovery.results[0].ok, true);
  assert.equal(recovery.results[0].ast[0].text, "ok-before");
  assert.equal(recovery.results[1].ok, false);
  assert.match(recovery.results[1].error, /step limit/);
  assert.equal(recovery.results[2].ok, true);
  assert.equal(recovery.results[2].ast[0].text, "ok-after");
  console.log("PASS: wasm jargon_execute_batch equivalence, isolation & step-limit recovery");
}

console.log("\nAll WASM smoke tests passed!");
