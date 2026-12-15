// hyprcursorblur: the Hyprland side of the plugin. All the motion blur logic lives in the Rust engine (core/); this file only
// wires it to the compositor: config values, pointer motion, the render pass and a toggle dispatcher.

// Standard headers first, so the access hack below only touches Hyprland's render pass.
#include <any>
#include <chrono>
#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <unordered_map>
#include <vector>

// The blur belongs *under* a software-rendered cursor, but the cursor's element is already in the pass by the last render
// stage. Reaching into the pass is the only way to slot the blur in before it (no hook needed, so this never fights other
// cursor plugins such as hypr-dynamic-cursors over the same functions).
#define private public
#include <hyprland/src/render/pass/Pass.hpp>
#undef private

#include <hyprland/src/plugins/PluginAPI.hpp>
#include <hyprland/src/event/EventBus.hpp>
#include <hyprland/src/render/Renderer.hpp>
#include <hyprland/src/pointer/PointerManager.hpp>
#include <hyprland/src/output/Monitor.hpp>
#include <hyprland/src/state/MonitorState.hpp>
#include <hyprland/src/managers/fullscreen/FullscreenController.hpp>
#include <hyprland/src/managers/eventLoop/EventLoopManager.hpp>
#include <hyprland/src/config/values/types/BoolValue.hpp>
#include <hyprland/src/config/values/types/IntValue.hpp>
#include <hyprland/src/debug/log/Logger.hpp>

extern "C" {
#include <lua.h>
#include <lauxlib.h>
}

#include "globals.hpp"
#include "cursorblur.h"
#include "BlurPassElement.hpp"

using namespace Config::Values;

namespace {
    CbEngine*                                                  g_engine = nullptr;
    const auto                                                 g_start  = std::chrono::steady_clock::now();
    std::vector<CbCopy>                                        g_copies;

    SP<CBoolValue>                                             c_enabled, c_pauseFullscreen;
    SP<CIntValue>                                              c_opacity, c_minSpeed, c_trailMs;

    std::vector<CHyprSignalListener>                           g_listeners;
    std::unordered_map<MONITORID, CBox>                        g_drawn;  // per monitor: what this frame's blur covers (local logical)
    std::unordered_map<MONITORID, UP<SEventLoopDoLaterLock>>   g_laters; // per monitor: queued damage for the next frame

    double nowMs() {
        return std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - g_start).count();
    }

    // Logical px per cm on the main monitor (the one at 0,0): turns the minimum speed from cm/s of hand movement into px/s.
    // Falls back to 96 dpi when the monitor reports no sensible physical size.
    double pxPerCm() {
        const auto& mons = State::monitorState()->monitors();
        PHLMONITOR  main;
        for (const auto& m : mons) {
            if (m->m_position == Vector2D{0, 0}) {
                main = m;
                break;
            }
        }
        if (!main && !mons.empty())
            main = mons.front();

        if (main && main->m_output) {
            // diagonals: the same whichever way the monitor is rotated (m_size is after the transform, the physical size before)
            const double MM = main->m_output->physicalSize.size();
            const double PX = main->m_size.size();
            if (MM >= 170 && MM <= 3000 && PX >= 400)
                return PX / (MM / 10.0);
        }
        return 96.0 / 2.54;
    }

    bool paused(const PHLMONITOR& mon) {
        return c_pauseFullscreen->value() && Fullscreen::controller()->hasFullscreen(mon);
    }

    std::optional<CbCursor> cursor() {
        if (!g_pHyprRenderer->shouldRenderCursor())
            return std::nullopt;
        const auto& img  = Pointer::mgr()->currentCursorImage();
        const auto  SIZE = img.logicalSize();
        if (SIZE.x <= 0 || SIZE.y <= 0)
            return std::nullopt;
        return CbCursor{.hotspot_x = img.hotspot.x, .hotspot_y = img.hotspot.y, .w = SIZE.x, .h = SIZE.y};
    }

    // Damages a monitor-local logical rect (with a pixel of slack for rounding).
    void damageLocal(const PHLMONITOR& mon, const CbRect& r) {
        CBox box = {r.x - 1, r.y - 1, r.w + 2, r.h + 2};
        mon->addDamage(box.scale(mon->m_scale).round());
    }

    void pushSettings() {
        cb_set_settings(g_engine,
                        CbSettings{
                            .enabled      = (bool)c_enabled->value(),
                            .opacity      = (int32_t)c_opacity->value(),
                            .min_speed_cm = (int32_t)c_minSpeed->value(),
                            .trail_ms     = (int32_t)c_trailMs->value(),
                        });
    }

    void onMove(const Vector2D& pos) {
        if (!cb_enabled(g_engine))
            return;

        const auto MON = State::monitorState()->query().vec(pos).run();
        if (!MON)
            return;

        // nothing to draw in a fullscreen app: don't record, and above all don't cause extra frames in a game
        if (paused(MON)) {
            cb_clear(g_engine);
            return;
        }

        const auto LOCAL   = pos - MON->m_position;
        const bool DRAWING = cb_on_move(g_engine, (int64_t)MON->m_id, LOCAL.x, LOCAL.y, nowMs(), MON->m_size.x, MON->m_size.y, pxPerCm());
        if (!DRAWING)
            return;

        const auto CUR = cursor();
        CbRect     r;
        if (CUR && cb_trail_bounds(g_engine, &*CUR, &r))
            damageLocal(MON, r);
    }

    // Adds the blur to the pass: under the cursor when it is drawn in software, else on top (a hardware cursor sits above it).
    void addBlur(Render::CRenderContext& ctx, const PHLMONITOR& mon, UP<IPassElement>&& el) {
        auto& pass = Render::IHyprRenderer::currentPass(ctx);

        if (Pointer::mgr()->softwareLockedFor(mon)) {
            const auto POINTER = Pointer::mgr()->position() - mon->m_position;
            auto&      elems   = pass.m_passElements;
            // the cursor is one of the last few elements (only a DPMS fade may follow it)
            const size_t STOP = elems.size() > 4 ? elems.size() - 4 : 0;
            for (size_t i = elems.size(); i-- > STOP;) {
                const std::string NAME = elems[i].element->passName();
                if (NAME != "CTexPassElement" && NAME != "CCursorPassElement")
                    continue;
                const auto BOX = elems[i].element->boundingBox(ctx);
                if (!BOX || !BOX->copy().expand(2).containsPoint(POINTER))
                    continue;
                elems.insert(elems.begin() + i, Render::CRenderPass::SPassElementData{.element = std::move(el)});
                return;
            }
        }

        g_pHyprRenderer->addPassElement(ctx, std::move(el));
    }

    void onRender(const Event::SRenderStageEvent& ev) {
        const auto& MON = ev.monitor;
        if (!MON)
            return;

        if (ev.stage == RENDER_POST) {
            // The blur is still on screen: damage it for the next frame, so it keeps fading (and gets cleared) after the mouse
            // stops. Deferred to the event loop, as this frame's damage is being committed right now.
            const auto IT = g_drawn.find(MON->m_id);
            if (IT == g_drawn.end())
                return;
            const CBox BOX = IT->second;
            g_drawn.erase(IT);
            g_laters[MON->m_id] = g_pEventLoopManager->doLaterLock([weak = PHLMONITORREF{MON}, BOX] {
                if (const auto M = weak.lock())
                    damageLocal(M, CbRect{BOX.x, BOX.y, BOX.w, BOX.h});
            });
            return;
        }

        if (ev.stage != RENDER_LAST_MOMENT || !ev.context || !cb_enabled(g_engine) || paused(MON))
            return;

        const auto CUR = cursor();
        if (!CUR)
            return;
        const auto TEX = Pointer::mgr()->getCurrentCursorTexture();
        if (!TEX)
            return;

        CbRect       bounds{};
        const size_t N = cb_frame(g_engine, (int64_t)MON->m_id, nowMs(), pxPerCm(), &*CUR, g_copies.data(), g_copies.size(), &bounds);
        if (N == 0)
            return;

        CBlurPassElement::SData data;
        data.tex    = TEX;
        data.size   = {CUR->w, CUR->h};
        data.bounds = CBox{bounds.x, bounds.y, bounds.w, bounds.h};
        data.copies.reserve(N);
        for (size_t i = 0; i < N; i++)
            data.copies.push_back({.pos = {g_copies[i].x, g_copies[i].y}, .a = g_copies[i].a});

        g_drawn[MON->m_id] = data.bounds;
        addBlur(ev.context->get(), MON, makeUnique<CBlurPassElement>(std::move(data)));
    }

    // hl.plugin.cursorblur.toggle(): flips the blur on or off until the config is next loaded
    int luaToggle(lua_State*) {
        const bool ON = cb_toggle(g_engine);
        HyprlandAPI::addNotification(PHANDLE, ON ? "[cursorblur] on" : "[cursorblur] off", CHyprColor{0.48, 0.64, 0.86, 1.0}, 1500);
        return 0;
    }

    // hl.plugin.cursorblur.dsp_toggle(): a dispatcher for binds, like the ones under hl.dsp. It returns a plain Lua function
    // that looks the toggle up when the bind fires: a C closure would point into this library, and a bind that outlives
    // `hyprctl plugin unload` would then jump into unmapped memory.
    int luaToggleDispatcher(lua_State* L) {
        static constexpr const char* SRC =
            "return function() local p = hl.plugin and hl.plugin.cursorblur; if p and p.toggle then p.toggle() end end";
        if (luaL_loadstring(L, SRC) != LUA_OK)
            return lua_error(L);
        lua_call(L, 0, 1);
        return 1;
    }

    template <typename T, typename... A>
    SP<T> addValue(A&&... args) {
        auto v = makeShared<T>(std::forward<A>(args)...);
        HyprlandAPI::addConfigValueV2(PHANDLE, v);
        return v;
    }
}

APICALL EXPORT PLUGIN_DESCRIPTION_INFO PLUGIN_INIT(HANDLE handle) {
    PHANDLE = handle;

    const std::string COMPOSITOR_HASH = __hyprland_api_get_hash();
    const std::string CLIENT_HASH     = __hyprland_api_get_client_hash();
    if (COMPOSITOR_HASH != CLIENT_HASH) {
        HyprlandAPI::addNotification(PHANDLE, "[cursorblur] failed to load: built for a different Hyprland", CHyprColor{1.0, 0.2, 0.2, 1.0}, 10000);
        throw std::runtime_error(std::format("[cursorblur] version mismatch, built against {}, running {}", CLIENT_HASH, COMPOSITOR_HASH));
    }

    g_engine = cb_engine_new();
    if (!g_engine)
        throw std::runtime_error("[cursorblur] could not create the engine");
    g_copies.resize(cb_copy_buf());

    // clang-format off
    c_enabled         = addValue<CBoolValue>("plugin:cursorblur:enabled",          "draw the cursor motion blur", true);
    c_opacity         = addValue<CIntValue>("plugin:cursorblur:opacity",           "how solid the blur is right behind the pointer, in % (1-100)", 50, SIntValueOptions{.min = 1, .max = 100});
    c_minSpeed        = addValue<CIntValue>("plugin:cursorblur:min_speed",         "pointer speed below which no blur is drawn, in cm/s on the main monitor (0: always)", 29, SIntValueOptions{.min = 0, .max = 100});
    c_trailMs         = addValue<CIntValue>("plugin:cursorblur:trail_ms",          "how far back in time the blur reaches, in ms (10-150)", 25, SIntValueOptions{.min = 10, .max = 150});
    c_pauseFullscreen = addValue<CBoolValue>("plugin:cursorblur:pause_fullscreen", "no blur on a monitor showing a fullscreen window", true);
    // clang-format on

    g_listeners.push_back(Event::bus()->m_events.config.reloaded.listen([] { pushSettings(); }));
    g_listeners.push_back(Event::bus()->m_events.input.mouse.move.listen([](Vector2D pos, Event::SCallbackInfo&) { onMove(pos); }));
    g_listeners.push_back(Event::bus()->m_events.render.stage.listen([](const Event::SRenderStageEvent& ev) { onRender(ev); }));

    HyprlandAPI::addLuaFunction(PHANDLE, "cursorblur", "toggle", ::luaToggle);
    HyprlandAPI::addLuaFunction(PHANDLE, "cursorblur", "dsp_toggle", ::luaToggleDispatcher);

    HyprlandAPI::reloadConfig();
    pushSettings();

    LOG(Log::INFO, "[cursorblur] loaded");
    return {"cursorblur", "motion blur for the mouse cursor (port of CursorMotionBlur)", "gravesxe", "0.1.0"};
}

APICALL EXPORT void PLUGIN_EXIT() {
    g_listeners.clear();
    g_laters.clear(); // drop queued damage callbacks: their code lives in this library
    g_drawn.clear();
    g_pHyprRenderer->context().m_pass.removeAllOfType("CCursorBlurPassElement");
    // redraw everything once, so no blur from the last frame stays on screen
    for (const auto& m : State::monitorState()->monitors())
        g_pHyprRenderer->damageMonitor(m);
    cb_engine_free(g_engine);
    g_engine = nullptr;
}

APICALL EXPORT std::string PLUGIN_API_VERSION() {
    return HYPRLAND_API_VERSION;
}
