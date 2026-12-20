#include "lua.h"
#include "lualib.h"
#include "luacode.h"

#include "embedded_libs.hpp"
#include "json.hpp"

#include <algorithm>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <map>
#include <memory>
#include <set>
#include <stdexcept>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <vector>

#ifdef __EMSCRIPTEN__
#include <emscripten/emscripten.h>
#define JARGON_EXPORT EMSCRIPTEN_KEEPALIVE
#else
#define JARGON_EXPORT
#endif

namespace {

using namespace jargon_json;

constexpr uint64_t DEFAULT_STEP_LIMIT = 1000000;
constexpr const char* REGISTRY_MODULES_KEY = "_JARGON_MODULES";
constexpr const char* REGISTRY_CTX_KEY = "_JARGON_VM_CTX";

struct VmContext {
    std::string speaker_state_prefix;
    std::string scene_state_prefix;
    std::map<std::string, JsonValue> world;
    std::unordered_set<std::string> denied_keys;
    std::vector<std::string> denied_prefixes;
    std::map<std::string, JsonValue> deltas;
    std::map<std::string, JsonValue> attributes;

    uint64_t seed0 = 0x9e3779b97f4a7c15ULL;
    uint64_t seed1 = 0xbf58476d1ce4e5b9ULL;
    uint64_t rng_counter = 0;

    uint64_t steps = 0;
    uint64_t step_limit = DEFAULT_STEP_LIMIT;
    bool aborted = false;
};

static uint64_t splitmix64(uint64_t x) {
    x += 0x9e3779b97f4a7c15ULL;
    x = (x ^ (x >> 30)) * 0xbf58476d1ce4e5b9ULL;
    x = (x ^ (x >> 27)) * 0x94d049bb133111ebULL;
    return x ^ (x >> 31);
}

static uint64_t hash_bytes(const std::string& s, uint64_t init) {
    uint64_t h = init;
    for (unsigned char c : s) {
        h ^= static_cast<uint64_t>(c);
        h = splitmix64(h);
    }
    return h;
}

static void seed_from_entropy(VmContext& ctx, const std::string& entropy) {
    if (entropy.empty()) {
        ctx.seed0 = 0x243f6a8885a308d3ULL;
        ctx.seed1 = 0x13198a2e03707344ULL;
        return;
    }
    ctx.seed0 = hash_bytes(entropy, 0x243f6a8885a308d3ULL);
    ctx.seed1 = hash_bytes(entropy, 0x13198a2e03707344ULL ^ static_cast<uint64_t>(entropy.size()));
}

static std::string normalize_prefix(const std::string& prefix) {
    if (prefix.empty()) return "";
    if (prefix.back() == '.') return prefix;
    return prefix + ".";
}

static std::string desugar_key(const VmContext& ctx, const std::string& key) {
    if (key.compare(0, 3, "me.") == 0 && !ctx.speaker_state_prefix.empty()) {
        return normalize_prefix(ctx.speaker_state_prefix) + key.substr(3);
    }
    if (key.compare(0, 5, "here.") == 0 && !ctx.scene_state_prefix.empty()) {
        return normalize_prefix(ctx.scene_state_prefix) + key.substr(5);
    }
    return key;
}

static VmContext* get_vm_ctx(lua_State* L) {
    lua_getfield(L, LUA_REGISTRYINDEX, REGISTRY_CTX_KEY);
    VmContext* ctx = static_cast<VmContext*>(lua_touserdata(L, -1));
    lua_pop(L, 1);
    return ctx;
}

static void push_json_to_luau(lua_State* L, const JsonValue& v) {
    if (v.is_null()) {
        lua_pushnil(L);
    } else if (v.is_bool()) {
        lua_pushboolean(L, v.as_bool() ? 1 : 0);
    } else if (v.is_number()) {
        lua_pushnumber(L, v.as_number());
    } else if (v.is_string()) {
        const auto& s = v.as_string();
        lua_pushlstring(L, s.data(), s.size());
    } else if (v.is_array()) {
        const auto& arr = v.as_array();
        lua_createtable(L, static_cast<int>(arr.size()), 0);
        for (size_t i = 0; i < arr.size(); ++i) {
            push_json_to_luau(L, arr[i]);
            lua_rawseti(L, -2, static_cast<int>(i + 1));
        }
    } else if (v.is_object()) {
        const auto& obj = v.as_object();
        lua_createtable(L, 0, static_cast<int>(obj.size()));
        for (const auto& kv : obj) {
            lua_pushlstring(L, kv.first.data(), kv.first.size());
            push_json_to_luau(L, kv.second);
            lua_settable(L, -3);
        }
    }
}

static JsonValue luau_to_json(lua_State* L, int idx, int depth = 0) {
    if (depth > 64) {
        luaL_error(L, "table nesting depth exceeded during JSON serialization");
    }
    int abs_idx = lua_absindex(L, idx);
    int t = lua_type(L, abs_idx);
    switch (t) {
        case LUA_TNIL:
            return JsonValue(nullptr);
        case LUA_TBOOLEAN:
            return JsonValue(lua_toboolean(L, abs_idx) != 0);
        case LUA_TNUMBER:
            return JsonValue(lua_tonumber(L, abs_idx));
        case LUA_TSTRING: {
            size_t len = 0;
            const char* s = lua_tolstring(L, abs_idx, &len);
            return JsonValue(std::string(s, len));
        }
        case LUA_TTABLE: {
            // Inspect keys to determine whether this table is an array (empty or 1..N contiguous) or an object
            int count = 0;
            int max_index = 0;
            bool is_array = true;

            lua_pushnil(L);
            while (lua_next(L, abs_idx) != 0) {
                ++count;
                if (lua_type(L, -2) == LUA_TNUMBER) {
                    double k = lua_tonumber(L, -2);
                    int ki = static_cast<int>(k);
                    if (k == static_cast<double>(ki) && ki >= 1) {
                        if (ki > max_index) max_index = ki;
                    } else {
                        is_array = false;
                    }
                } else {
                    is_array = false;
                }
                lua_pop(L, 1); // pop value, keep key
            }

            if (is_array && (count == 0 || max_index == count)) {
                JsonArray arr;
                arr.reserve(static_cast<size_t>(count));
                for (int i = 1; i <= count; ++i) {
                    lua_rawgeti(L, abs_idx, i);
                    arr.push_back(luau_to_json(L, -1, depth + 1));
                    lua_pop(L, 1);
                }
                return JsonValue(std::move(arr));
            } else {
                JsonObject obj;
                lua_pushnil(L);
                while (lua_next(L, abs_idx) != 0) {
                    std::string key;
                    int kt = lua_type(L, -2);
                    if (kt == LUA_TSTRING) {
                        size_t klen = 0;
                        const char* ks = lua_tolstring(L, -2, &klen);
                        key.assign(ks, klen);
                    } else if (kt == LUA_TNUMBER) {
                        double kd = lua_tonumber(L, -2);
                        char buf[64];
                        if (kd == std::trunc(kd)) {
                            std::snprintf(buf, sizeof(buf), "%.0f", kd);
                        } else {
                            std::snprintf(buf, sizeof(buf), "%.17g", kd);
                        }
                        key = buf;
                    } else {
                        lua_pop(L, 2);
                        luaL_error(L, "unsupported table key type in JSON conversion");
                    }
                    obj[std::move(key)] = luau_to_json(L, -1, depth + 1);
                    lua_pop(L, 1);
                }
                return JsonValue(std::move(obj));
            }
        }
        default:
            luaL_error(L, "unsupported Luau type '%s' in JSON conversion", lua_typename(L, t));
            return JsonValue(nullptr);
    }
}

static int host_read(lua_State* L) {
    VmContext* ctx = get_vm_ctx(L);
    if (!ctx) luaL_error(L, "missing VM context");

    size_t len = 0;
    const char* raw = luaL_checklstring(L, 1, &len);
    std::string raw_key(raw, len);
    std::string resolved = desugar_key(*ctx, raw_key);

    // 1. Check accumulated deltas first
    auto d_it = ctx->deltas.find(resolved);
    if (d_it != ctx->deltas.end()) {
        push_json_to_luau(L, d_it->second);
        lua_pushstring(L, "ok");
        return 2;
    }

    // 2. Check explicit denied keys / prefixes
    if (ctx->denied_keys.count(resolved) || ctx->denied_keys.count(raw_key)) {
        lua_pushnil(L);
        lua_pushstring(L, "denied");
        return 2;
    }
    for (const auto& pref : ctx->denied_prefixes) {
        if (!pref.empty() && resolved.compare(0, pref.size(), pref) == 0) {
            lua_pushnil(L);
            lua_pushstring(L, "denied");
            return 2;
        }
    }

    // 3. Check world map
    auto w_it = ctx->world.find(resolved);
    if (w_it == ctx->world.end() && resolved != raw_key) {
        w_it = ctx->world.find(raw_key);
    }
    if (w_it == ctx->world.end()) {
        lua_pushnil(L);
        lua_pushstring(L, "missing");
        return 2;
    }

    const JsonValue& entry = w_it->second;
    if (entry.is_object()) {
        const auto& obj = entry.as_object();
        auto st_it = obj.find("status");
        if (st_it != obj.end() && st_it->second.is_string()) {
            const std::string& st = st_it->second.as_string();
            if (st == "denied") {
                lua_pushnil(L);
                lua_pushstring(L, "denied");
                return 2;
            }
            if (st == "missing") {
                lua_pushnil(L);
                lua_pushstring(L, "missing");
                return 2;
            }
            if (st == "ok") {
                auto v_it = obj.find("value");
                if (v_it != obj.end()) {
                    push_json_to_luau(L, v_it->second);
                } else {
                    lua_pushnil(L);
                }
                lua_pushstring(L, "ok");
                return 2;
            }
        }
    }

    if (entry.is_null()) {
        lua_pushnil(L);
        lua_pushstring(L, "missing");
        return 2;
    }

    push_json_to_luau(L, entry);
    lua_pushstring(L, "ok");
    return 2;
}

static int host_delta(lua_State* L) {
    VmContext* ctx = get_vm_ctx(L);
    if (!ctx) luaL_error(L, "missing VM context");

    size_t len = 0;
    const char* raw = luaL_checklstring(L, 1, &len);
    std::string raw_key(raw, len);
    std::string resolved = desugar_key(*ctx, raw_key);

    luaL_checkany(L, 2);
    JsonValue val = luau_to_json(L, 2);
    ctx->deltas[resolved] = std::move(val);
    return 0;
}

static int host_attribute(lua_State* L) {
    VmContext* ctx = get_vm_ctx(L);
    if (!ctx) luaL_error(L, "missing VM context");

    size_t len = 0;
    const char* raw = luaL_checklstring(L, 1, &len);
    std::string key(raw, len);

    luaL_checkany(L, 2);
    JsonValue val = luau_to_json(L, 2);
    ctx->attributes[std::move(key)] = std::move(val);
    return 0;
}

static int host_random(lua_State* L) {
    VmContext* ctx = get_vm_ctx(L);
    if (!ctx) luaL_error(L, "missing VM context");

    int64_t a = static_cast<int64_t>(luaL_checkinteger(L, 1));
    int64_t b = static_cast<int64_t>(luaL_checkinteger(L, 2));
    if (a > b) {
        luaL_error(L, "random: lower bound (%lld) > upper bound (%lld)",
                   static_cast<long long>(a), static_cast<long long>(b));
    }

    std::string salt;
    if (lua_gettop(L) >= 3 && !lua_isnil(L, 3)) {
        size_t slen = 0;
        const char* s = luaL_tolstring(L, 3, &slen);
        if (s) salt.assign(s, slen);
        lua_pop(L, 1);
    }

    ctx->rng_counter += 1;
    uint64_t state = ctx->seed0 ^ splitmix64(ctx->rng_counter);
    if (!salt.empty()) {
        state ^= hash_bytes(salt, ctx->seed1);
    } else {
        state ^= ctx->seed1;
    }

    auto next_word = [&state]() -> uint64_t {
        state = splitmix64(state);
        return splitmix64(state ^ 0x517cc1b727220a95ULL);
    };

    uint64_t span = static_cast<uint64_t>(b) - static_cast<uint64_t>(a);
    if (span == UINT64_MAX) {
        uint64_t w = next_word();
        lua_pushnumber(L, static_cast<double>(static_cast<int64_t>(w)));
        return 1;
    }

    uint64_t range = span + 1ULL;
    uint64_t threshold = (0ULL - range) % range;
    uint64_t w;
    do {
        w = next_word();
    } while (w < threshold);

    int64_t res = a + static_cast<int64_t>(w % range);
    lua_pushnumber(L, static_cast<double>(res));
    return 1;
}

static std::string canonical_builtin_name(const std::string& name) {
    if (name == "abcd" || name == "./abcd" || name == "../lib/abcd" || name == "@lib/abcd") {
        return "abcd";
    }
    if (name == "generast" || name == "./generast" || name == "../lib/generast" || name == "@lib/generast") {
        return "generast";
    }
    return "";
}

constexpr size_t MAX_BYTECODE_CACHE_ENTRIES = 128;

static const std::string& compile_cached_bytecode(const std::string& cache_key, const char* src, size_t src_len, const std::string& err_label) {
    static std::unordered_map<std::string, std::string> cache;
    auto it = cache.find(cache_key);
    if (it != cache.end()) {
        return it->second;
    }
    size_t bc_size = 0;
    char* bc = luau_compile(src, src_len, nullptr, &bc_size);
    if (!bc) {
        throw std::runtime_error("failed to compile " + err_label);
    }
    std::string compiled(bc, bc_size);
    std::free(bc);
    if (cache.size() >= MAX_BYTECODE_CACHE_ENTRIES) {
        cache.clear();
    }
    auto [inserted_it, _] = cache.emplace(cache_key, std::move(compiled));
    return inserted_it->second;
}

static int host_require(lua_State* L) {
    size_t len = 0;
    const char* raw = luaL_checklstring(L, 1, &len);
    std::string mod_name(raw, len);
    std::string canon = canonical_builtin_name(mod_name);
    if (canon.empty()) {
        luaL_error(L, "error requiring module \"%s\": not found", mod_name.c_str());
    }

    luaL_findtable(L, LUA_REGISTRYINDEX, REGISTRY_MODULES_KEY, 4);
    lua_getfield(L, -1, canon.c_str());
    if (!lua_isnil(L, -1)) {
        lua_remove(L, -2); // remove _MODULES table
        return 1;
    }
    lua_pop(L, 1); // pop nil

    const char* src = (canon == "abcd") ? jargon_embedded::kAbcdSource : jargon_embedded::kGenerastSource;
    size_t src_len = std::strlen(src);
    std::string chunk_name = "=builtin:" + canon;

    int load_res = 0;
    try {
        const std::string& bc = compile_cached_bytecode("__builtin__:" + canon, src, src_len, "builtin '" + canon + "'");
        load_res = luau_load(L, chunk_name.c_str(), bc.data(), bc.size(), 0);
    } catch (const std::exception& e) {
        luaL_error(L, "%s", e.what());
    }

    if (load_res != 0) {
        const char* msg = lua_tostring(L, -1);
        luaL_error(L, "failed to load builtin '%s': %s", canon.c_str(), msg ? msg : "unknown error");
    }

    if (lua_pcall(L, 0, 1, 0) != 0) {
        const char* msg = lua_tostring(L, -1);
        luaL_error(L, "error executing builtin '%s': %s", canon.c_str(), msg ? msg : "unknown error");
    }

    // Cache module in _JARGON_MODULES[canon]
    lua_pushvalue(L, -1);
    lua_setfield(L, -3, canon.c_str());
    lua_remove(L, -2); // remove _JARGON_MODULES table
    return 1;
}

static void vm_interrupt(lua_State* L, int gc) {
    if (gc >= 0) return;
    VmContext* ctx = static_cast<VmContext*>(lua_callbacks(L)->userdata);
    if (!ctx) return;
    if (ctx->aborted || ++ctx->steps > ctx->step_limit) {
        ctx->aborted = true;
        luaL_error(L, "execution step limit exceeded");
    }
}

static std::unique_ptr<lua_State, void (*)(lua_State*)> create_vm(VmContext& ctx) {
    std::unique_ptr<lua_State, void (*)(lua_State*)> state(luaL_newstate(), lua_close);
    lua_State* L = state.get();
    if (!L) {
        throw std::runtime_error("failed to create Luau state");
    }

    luaL_openlibs(L);

    lua_pushlightuserdata(L, &ctx);
    lua_setfield(L, LUA_REGISTRYINDEX, REGISTRY_CTX_KEY);

    lua_pushcfunction(L, host_read, "read");
    lua_setglobal(L, "read");
    lua_pushcfunction(L, host_delta, "delta");
    lua_setglobal(L, "delta");
    lua_pushcfunction(L, host_attribute, "attribute");
    lua_setglobal(L, "attribute");
    lua_pushcfunction(L, host_random, "random");
    lua_setglobal(L, "random");
    lua_pushcfunction(L, host_require, "require");
    lua_setglobal(L, "require");

    luaL_sandbox(L);
    luaL_sandboxthread(L);

    lua_Callbacks* cb = lua_callbacks(L);
    cb->userdata = &ctx;
    cb->interrupt = vm_interrupt;

    return state;
}

struct ScriptItem {
    std::string name;
    std::string code;
};

static std::vector<ScriptItem> parse_scripts(const JsonObject& req) {
    auto it = req.find("scripts");
    if (it == req.end() || !it->second.is_array()) {
        throw std::runtime_error("request must contain 'scripts' array");
    }
    std::vector<ScriptItem> scripts;
    const auto& arr = it->second.as_array();
    scripts.reserve(arr.size());
    for (size_t i = 0; i < arr.size(); ++i) {
        if (arr[i].is_string()) {
            scripts.push_back({"script_" + std::to_string(i), arr[i].as_string()});
        } else if (arr[i].is_object()) {
            const auto& obj = arr[i].as_object();
            auto c_it = obj.find("code");
            if (c_it == obj.end() || !c_it->second.is_string()) {
                throw std::runtime_error("script object missing string 'code'");
            }
            std::string name = "script_" + std::to_string(i);
            auto n_it = obj.find("name");
            if (n_it != obj.end() && n_it->second.is_string()) {
                name = n_it->second.as_string();
            }
            scripts.push_back({std::move(name), c_it->second.as_string()});
        } else {
            throw std::runtime_error("invalid entry in 'scripts' array");
        }
    }
    return scripts;
}

static void load_script_module(lua_State* L, const ScriptItem& script) {
    const std::string& bc = compile_cached_bytecode(
        "script:" + script.code,
        script.code.data(),
        script.code.size(),
        "script '" + script.name + "'"
    );
    std::string chunk = "=" + script.name;
    int load_res = luau_load(L, chunk.c_str(), bc.data(), bc.size(), 0);
    if (load_res != 0) {
        const char* msg = lua_tostring(L, -1);
        std::string err = msg ? msg : "compile/load error";
        lua_pop(L, 1);
        throw std::runtime_error(script.name + ": " + err);
    }

    if (lua_pcall(L, 0, 1, 0) != 0) {
        const char* msg = lua_tostring(L, -1);
        std::string err = msg ? msg : "runtime error";
        lua_pop(L, 1);
        throw std::runtime_error(script.name + ": " + err);
    }

    if (!lua_istable(L, -1)) {
        lua_pop(L, 1);
        throw std::runtime_error(script.name + ": script must return a table");
    }
}

static void push_host_ctx_table(lua_State* L) {
    lua_createtable(L, 0, 4);
    lua_getglobal(L, "read");
    lua_setfield(L, -2, "read");
    lua_getglobal(L, "delta");
    lua_setfield(L, -2, "delta");
    lua_getglobal(L, "attribute");
    lua_setfield(L, -2, "attribute");
    lua_getglobal(L, "random");
    lua_setfield(L, -2, "random");
}

static std::string make_error_response(const std::string& err) {
    JsonObject obj;
    obj["ok"] = JsonValue(false);
    obj["error"] = JsonValue(err);
    return dump(JsonValue(std::move(obj)));
}

static void configure_vm_context(VmContext& ctx, const JsonObject& req) {
    if (auto it = req.find("step_limit"); it != req.end() && it->second.is_number()) {
        double d = it->second.as_number();
        if (d >= 1.0) {
            ctx.step_limit = static_cast<uint64_t>(d);
        }
    }
    if (auto it = req.find("speaker_state_prefix"); it != req.end() && it->second.is_string()) {
        ctx.speaker_state_prefix = it->second.as_string();
    }
    if (auto it = req.find("scene_state_prefix"); it != req.end() && it->second.is_string()) {
        ctx.scene_state_prefix = it->second.as_string();
    }
    if (auto it = req.find("entropy"); it != req.end() && it->second.is_string()) {
        seed_from_entropy(ctx, it->second.as_string());
    } else {
        seed_from_entropy(ctx, "");
    }
    if (auto it = req.find("world"); it != req.end() && it->second.is_object()) {
        ctx.world = it->second.as_object();
    }
    if (auto it = req.find("denied_keys"); it != req.end() && it->second.is_array()) {
        for (const auto& item : it->second.as_array()) {
            if (item.is_string()) {
                ctx.denied_keys.insert(item.as_string());
            }
        }
    }
    if (auto it = req.find("denied_prefixes"); it != req.end() && it->second.is_array()) {
        for (const auto& item : it->second.as_array()) {
            if (item.is_string()) {
                ctx.denied_prefixes.push_back(item.as_string());
            }
        }
    }
}

} // namespace

extern "C" {

JARGON_EXPORT const char* jargon_declare(const char* request_json) {
    static thread_local std::string result_buf;
    try {
        if (!request_json) {
            throw std::runtime_error("null request_json");
        }
        JsonValue req_val = parse(request_json);
        if (!req_val.is_object()) {
            throw std::runtime_error("request must be a JSON object");
        }
        const auto& req = req_val.as_object();

        VmContext ctx;
        configure_vm_context(ctx, req);
        auto scripts = parse_scripts(req);

        std::string input;
        if (auto it = req.find("input"); it != req.end() && it->second.is_string()) {
            input = it->second.as_string();
        }

        auto state = create_vm(ctx);
        lua_State* L = state.get();

        JsonArray merged_keys;
        std::set<std::string> seen_keys;
        JsonArray per_script;

        for (const auto& script : scripts) {
            load_script_module(L, script); // pushes module table
            std::string mod_name = script.name;
            lua_getfield(L, -1, "name");
            if (lua_isstring(L, -1)) {
                mod_name = lua_tostring(L, -1);
            }
            lua_pop(L, 1);

            JsonArray script_keys;
            lua_getfield(L, -1, "declare");
            if (lua_isfunction(L, -1)) {
                lua_pushlstring(L, input.data(), input.size());
                if (lua_pcall(L, 1, 1, 0) != 0) {
                    const char* msg = lua_tostring(L, -1);
                    std::string err = msg ? msg : "declare failed";
                    lua_pop(L, 2);
                    throw std::runtime_error(mod_name + ".declare: " + err);
                }
                if (lua_istable(L, -1)) {
                    JsonValue keys_val = luau_to_json(L, -1);
                    if (keys_val.is_array()) {
                        for (const auto& kv : keys_val.as_array()) {
                            if (kv.is_string()) {
                                const std::string& k = kv.as_string();
                                script_keys.push_back(JsonValue(k));
                                if (seen_keys.insert(k).second) {
                                    merged_keys.push_back(JsonValue(k));
                                }
                            }
                        }
                    }
                }
                lua_pop(L, 1); // pop declare result
            } else {
                lua_pop(L, 1); // pop non-function declare
            }

            lua_pop(L, 1); // pop module table

            JsonObject ps;
            ps["name"] = JsonValue(mod_name);
            ps["keys"] = JsonValue(std::move(script_keys));
            per_script.push_back(JsonValue(std::move(ps)));
        }

        JsonObject resp;
        resp["ok"] = JsonValue(true);
        resp["keys"] = JsonValue(std::move(merged_keys));
        resp["per_script"] = JsonValue(std::move(per_script));
        result_buf = dump(JsonValue(std::move(resp)));
    } catch (const std::exception& e) {
        result_buf = make_error_response(e.what());
    } catch (...) {
        result_buf = make_error_response("unknown internal error");
    }
    return result_buf.c_str();
}

JARGON_EXPORT const char* jargon_execute(const char* request_json) {
    static thread_local std::string result_buf;
    try {
        if (!request_json) {
            throw std::runtime_error("null request_json");
        }
        JsonValue req_val = parse(request_json);
        if (!req_val.is_object()) {
            throw std::runtime_error("request must be a JSON object");
        }
        const auto& req = req_val.as_object();

        VmContext ctx;
        configure_vm_context(ctx, req);
        auto scripts = parse_scripts(req);

        JsonValue initial_ast;
        if (auto it = req.find("ast"); it != req.end() && !it->second.is_null()) {
            initial_ast = it->second;
        } else {
            std::string input;
            if (auto iit = req.find("input"); iit != req.end() && iit->second.is_string()) {
                input = iit->second.as_string();
            }
            JsonObject text_node;
            text_node["type"] = JsonValue("Text");
            text_node["text"] = JsonValue(std::move(input));
            JsonArray arr;
            arr.push_back(JsonValue(std::move(text_node)));
            initial_ast = JsonValue(std::move(arr));
        }

        auto state = create_vm(ctx);
        lua_State* L = state.get();

        push_json_to_luau(L, initial_ast); // stack: [ast]
        push_host_ctx_table(L);            // stack: [ast, ctx]

        for (const auto& script : scripts) {
            load_script_module(L, script); // stack: [ast, ctx, mod]
            lua_getfield(L, -1, "run");    // stack: [ast, ctx, mod, run_fn]
            if (!lua_isfunction(L, -1)) {
                lua_pop(L, 2); // pop run_fn, mod
                throw std::runtime_error(script.name + ": missing 'run' function");
            }
            lua_pushvalue(L, -4); // push ast
            lua_pushvalue(L, -4); // push ctx
            if (lua_pcall(L, 2, 1, 0) != 0) {
                const char* msg = lua_tostring(L, -1);
                std::string err = msg ? msg : "runtime error";
                lua_pop(L, 2); // pop err, mod
                throw std::runtime_error(script.name + ".run: " + err);
            }
            // stack: [old_ast, ctx, mod, new_ast]
            lua_replace(L, -4); // stack: [new_ast, ctx, mod]
            lua_pop(L, 1);      // stack: [new_ast, ctx]
        }

        lua_pop(L, 1); // pop ctx -> stack: [final_ast]
        JsonValue final_ast = luau_to_json(L, -1);
        lua_pop(L, 1);

        JsonObject resp;
        resp["ok"] = JsonValue(true);
        resp["ast"] = std::move(final_ast);
        resp["deltas"] = JsonValue(std::move(ctx.deltas));
        resp["attributes"] = JsonValue(std::move(ctx.attributes));
        result_buf = dump(JsonValue(std::move(resp)));
    } catch (const std::exception& e) {
        result_buf = make_error_response(e.what());
    } catch (...) {
        result_buf = make_error_response("unknown internal error");
    }
    return result_buf.c_str();
}

static JsonValue extract_initial_ast(const JsonObject& req) {
    if (auto it = req.find("ast"); it != req.end() && !it->second.is_null()) {
        return it->second;
    }
    std::string input;
    if (auto iit = req.find("input"); iit != req.end() && iit->second.is_string()) {
        input = iit->second.as_string();
    }
    JsonObject text_node;
    text_node["type"] = JsonValue("Text");
    text_node["text"] = JsonValue(std::move(input));
    JsonArray arr;
    arr.push_back(JsonValue(std::move(text_node)));
    return JsonValue(std::move(arr));
}

JARGON_EXPORT const char* jargon_execute_batch(const char* request_json) {
    static thread_local std::string result_buf;
    try {
        if (!request_json) {
            throw std::runtime_error("null request_json");
        }
        JsonValue req_val = parse(request_json);
        if (!req_val.is_object()) {
            throw std::runtime_error("request must be a JSON object");
        }
        const auto& req = req_val.as_object();
        auto scripts = parse_scripts(req);

        auto items_it = req.find("items");
        if (items_it == req.end() || !items_it->second.is_array()) {
            throw std::runtime_error("batch request must contain 'items' array");
        }
        const auto& items = items_it->second.as_array();

        VmContext ctx;
        std::unique_ptr<lua_State, void (*)(lua_State*)> state(nullptr, lua_close);
        int run_fns_base = 0;
        int ctx_table_idx = 0;

        auto ensure_loaded_vm = [&]() {
            ctx = VmContext{};
            state = create_vm(ctx);
            lua_State* L = state.get();
            push_host_ctx_table(L);
            ctx_table_idx = lua_gettop(L); // 1
            run_fns_base = ctx_table_idx + 1;
            for (const auto& script : scripts) {
                load_script_module(L, script); // [ctx, ..., mod]
                lua_getfield(L, -1, "run");    // [ctx, ..., mod, run_fn]
                if (!lua_isfunction(L, -1)) {
                    lua_pop(L, 2);
                    throw std::runtime_error(script.name + ": missing 'run' function");
                }
                lua_remove(L, -2); // drop mod, keep run_fn
            }
        };

        ensure_loaded_vm();

        JsonArray results;
        results.reserve(items.size());
        const int num_scripts = static_cast<int>(scripts.size());

        for (const auto& item_val : items) {
            if (!item_val.is_object()) {
                JsonObject err_obj;
                err_obj["ok"] = JsonValue(false);
                err_obj["error"] = JsonValue("batch item must be an object");
                results.push_back(JsonValue(std::move(err_obj)));
                continue;
            }
            const auto& item = item_val.as_object();
            ctx = VmContext{};
            configure_vm_context(ctx, item);
            JsonValue initial_ast = extract_initial_ast(item);

            lua_State* L = state.get();
            const int saved_top = lua_gettop(L);
            try {
                push_json_to_luau(L, initial_ast); // stack: [..., ast]
                for (int i = 0; i < num_scripts; ++i) {
                    lua_pushvalue(L, run_fns_base + i); // run_fn
                    lua_pushvalue(L, -2);               // ast
                    lua_pushvalue(L, ctx_table_idx);    // ctx
                    if (lua_pcall(L, 2, 1, 0) != 0) {
                        const char* msg = lua_tostring(L, -1);
                        std::string err = msg ? msg : "runtime error";
                        lua_settop(L, saved_top);
                        throw std::runtime_error(scripts[static_cast<size_t>(i)].name + ".run: " + err);
                    }
                    lua_replace(L, -2); // replace ast with new_ast
                }

                JsonValue final_ast = luau_to_json(L, -1);
                lua_settop(L, saved_top);

                JsonObject ok_obj;
                ok_obj["ok"] = JsonValue(true);
                ok_obj["ast"] = std::move(final_ast);
                ok_obj["deltas"] = JsonValue(std::move(ctx.deltas));
                ok_obj["attributes"] = JsonValue(std::move(ctx.attributes));
                results.push_back(JsonValue(std::move(ok_obj)));
            } catch (const std::exception& e) {
                JsonObject err_obj;
                err_obj["ok"] = JsonValue(false);
                err_obj["error"] = JsonValue(e.what());
                results.push_back(JsonValue(std::move(err_obj)));
                if (ctx.aborted) {
                    ensure_loaded_vm();
                } else {
                    lua_settop(L, saved_top);
                }
            }
        }

        JsonObject resp;
        resp["ok"] = JsonValue(true);
        resp["results"] = JsonValue(std::move(results));
        result_buf = dump(JsonValue(std::move(resp)));
    } catch (const std::exception& e) {
        result_buf = make_error_response(e.what());
    } catch (...) {
        result_buf = make_error_response("unknown internal error");
    }
    return result_buf.c_str();
}

JARGON_EXPORT const char* jargon_inspect(const char* request_json) {
    static thread_local std::string result_buf;
    try {
        if (!request_json) {
            throw std::runtime_error("null request_json");
        }
        JsonValue req_val = parse(request_json);
        if (!req_val.is_object()) {
            throw std::runtime_error("request must be a JSON object");
        }
        const auto& req = req_val.as_object();

        VmContext ctx;
        configure_vm_context(ctx, req);
        auto scripts = parse_scripts(req);

        auto state = create_vm(ctx);
        lua_State* L = state.get();

        JsonArray out_scripts;
        for (const auto& script : scripts) {
            load_script_module(L, script); // stack: [mod]

            JsonObject meta;
            std::string mod_name = script.name;
            lua_getfield(L, -1, "name");
            if (lua_isstring(L, -1)) {
                mod_name = lua_tostring(L, -1);
            }
            lua_pop(L, 1);
            meta["name"] = JsonValue(mod_name);

            lua_getfield(L, -1, "label");
            if (lua_isstring(L, -1)) {
                size_t len = 0;
                const char* s = lua_tolstring(L, -1, &len);
                meta["label"] = JsonValue(std::string(s, len));
            }
            lua_pop(L, 1);

            lua_getfield(L, -1, "description");
            if (lua_isstring(L, -1)) {
                size_t len = 0;
                const char* s = lua_tolstring(L, -1, &len);
                meta["description"] = JsonValue(std::string(s, len));
            }
            lua_pop(L, 1);

            lua_getfield(L, -1, "icon");
            if (lua_isstring(L, -1)) {
                size_t len = 0;
                const char* s = lua_tolstring(L, -1, &len);
                meta["icon"] = JsonValue(std::string(s, len));
            }
            lua_pop(L, 1);

            lua_pop(L, 1); // pop mod
            out_scripts.push_back(JsonValue(std::move(meta)));
        }

        JsonObject resp;
        resp["ok"] = JsonValue(true);
        resp["scripts"] = JsonValue(std::move(out_scripts));
        result_buf = dump(JsonValue(std::move(resp)));
    } catch (const std::exception& e) {
        result_buf = make_error_response(e.what());
    } catch (...) {
        result_buf = make_error_response("unknown internal error");
    }
    return result_buf.c_str();
}

} // extern "C"
