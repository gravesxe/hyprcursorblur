#include "BlurPassElement.hpp"

#include <hyprland/src/render/Renderer.hpp>
#include <hyprland/src/render/pass/TexPassElement.hpp>
#include <hyprland/src/output/Monitor.hpp>

CBlurPassElement::CBlurPassElement(SData&& data) : m_data(std::move(data)) {
    ;
}

std::vector<UP<IPassElement>> CBlurPassElement::draw(Render::CRenderContext& ctx) {
    const auto  MON   = ctx.m_data.pMonitor;
    const float SCALE = MON ? MON->m_scale : 1.F;
    const auto  SIZE  = (m_data.size * SCALE).round();

    // oldest first, so the fresher copies near the pointer end up on top
    for (const auto& c : m_data.copies) {
        CBox box = {(c.pos * SCALE).round(), SIZE};
        g_pHyprRenderer->draw(ctx, CTexPassElement::SRenderData{.tex = m_data.tex, .box = box, .a = c.a}, ctx.m_data.damage);
    }

    return {};
}

bool CBlurPassElement::needsLiveBlur(Render::CRenderContext& ctx) {
    return false;
}

bool CBlurPassElement::needsPrecomputeBlur(Render::CRenderContext& ctx) {
    return false;
}

std::optional<CBox> CBlurPassElement::boundingBox(Render::CRenderContext& ctx) {
    return m_data.bounds;
}

CRegion CBlurPassElement::opaqueRegion(Render::CRenderContext& ctx) {
    return {}; // translucent everywhere
}
