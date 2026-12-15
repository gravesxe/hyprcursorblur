#pragma once

#include <hyprland/src/render/pass/PassElement.hpp>
#include <hyprland/src/render/Texture.hpp>

#include <optional>
#include <vector>

// The blur copies of one frame: the cursor picture drawn many times along its recent path, each with its own opacity.
class CBlurPassElement : public IPassElement {
  public:
    struct SCopy {
        Vector2D pos; // top-left, monitor-local logical coordinates
        float    a = 1.F;
    };

    struct SData {
        SP<Render::ITexture> tex;
        Vector2D             size;   // drawn size of one copy, logical
        CBox                 bounds; // all copies, monitor-local logical
        std::vector<SCopy>   copies;
    };

    CBlurPassElement(SData&& data);
    virtual ~CBlurPassElement() = default;

    virtual std::vector<UP<IPassElement>> draw(Render::CRenderContext& ctx);
    virtual bool                          needsLiveBlur(Render::CRenderContext& ctx);
    virtual bool                          needsPrecomputeBlur(Render::CRenderContext& ctx);
    virtual std::optional<CBox>           boundingBox(Render::CRenderContext& ctx);
    virtual CRegion                       opaqueRegion(Render::CRenderContext& ctx);

    virtual const char* passName() {
        return "CCursorBlurPassElement";
    }

    virtual ePassElementType type() {
        return EK_CUSTOM;
    }

  private:
    SData m_data;
};
