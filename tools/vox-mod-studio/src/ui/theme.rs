use gpui_kit::Hsla;
pub(crate) use vox_desktop_ui::theme::*;
use vox_vpack::NoiseNodeKind;

pub(crate) fn graph_node_accent(kind: NoiseNodeKind) -> Hsla {
    match kind {
        NoiseNodeKind::Noise2D | NoiseNodeKind::Noise3D | NoiseNodeKind::SubGraph => studio_info(),
        NoiseNodeKind::Constant => studio_muted(),
        NoiseNodeKind::ContextInput | NoiseNodeKind::Output => studio_ok(),
        NoiseNodeKind::DomainWarp | NoiseNodeKind::DomainWarp3D => studio_accent(),
        NoiseNodeKind::MathUnary
        | NoiseNodeKind::MathBinary
        | NoiseNodeKind::Interpolate
        | NoiseNodeKind::Remap
        | NoiseNodeKind::ThresholdGate
        | NoiseNodeKind::SmoothSelect
        | NoiseNodeKind::Clamp
        | NoiseNodeKind::Terrace => studio_info(),
    }
}
