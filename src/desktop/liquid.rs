//! Rune's lens shades the app content under each floating surface. The
//! desktop behind the window is a separate layer owned by the OS.
use super::Desktop;
use rune::{
    El,
    compose::{Compositor, DeviceKey, Frame},
    render::EffectPhase,
    wgpu::TextureFormat,
};
use rune_fx::{Fx, FxFrame, FxLayer, FxOptions, FxRenderer, FxSlot, LensParams, Shape, rgb};

// Mismatched bytecode makes FXC optimize the full UI shader on the window
// thread at every launch. Catch stale Rune revisions before packaging.
#[cfg(windows)]
const _: () = assert!(
    rune_render::dxbc::WGSL_MATCHES && rune_render::dxbc::ABI_MATCHES,
    "Pin Rune to a revision with matching precompiled Windows DX12 shaders"
);

pub(super) const RAIL: u32 = 1;
pub(super) const CAPTION: u32 = 2;
pub(super) const INSPECTOR: u32 = 3;
pub(super) const DETAILS: u32 = 4;
pub(super) const SELECTION: u32 = 5;

pub(super) fn lens(surface: El, mark: u32) -> El {
    surface
        .effect(mark)
        .effect_backdrop(true)
        .effect_applies_opacity(true)
}

struct Cache {
    device: DeviceKey,
    format: TextureFormat,
    renderer: FxRenderer,
}

#[derive(Default)]
pub(super) struct LiquidGlass {
    cache: Option<Cache>,
    indices: Vec<u32>,
    layers: Vec<FxLayer>,
    slots: Vec<FxSlot>,
}

impl Compositor<Desktop> for LiquidGlass {
    fn release_gpu(&mut self) {
        self.cache = None;
    }

    fn render(&mut self, frame: &mut Frame<'_, Desktop>) {
        let clear = frame.rt.clear_color();
        if frame.rt.system_reduced_transparency() || frame.effect_slots().next().is_none() {
            frame.prepare_ui();
            frame.ui.draw(frame.encoder, frame.target, clear);
            return;
        }

        self.indices.clear();
        self.layers.clear();
        self.slots.clear();
        for slot in frame.effect_slots() {
            let scale = slot.scale;
            let [x, y, w, h] = slot.rect.map(|v| v / scale);
            let radius = slot.instance.radii[0].abs() / scale;
            let compact = matches!(slot.mark, CAPTION | SELECTION);
            let params = LensParams {
                bevel: if compact { 6. } else { 12. },
                depth: if compact { 7. } else { 14. },
                dispersion: 0.12,
                magnification: 1.025,
                frost: if compact { 0.18 } else { 0.35 },
                rim: if compact { 0.95 } else { 0.72 },
                shadow: 0.24,
                tint: rgb(0x25252a),
                veil: 0.24,
                ..Default::default()
            };
            // Leave some transmittance for the native Windows backdrop.
            let opacity = if compact { 0.68 } else { 0.50 };
            self.indices.push(slot.index);
            self.layers.push(
                Fx::lens(params)
                    .on(Shape::rounded(x, y, w, h, radius))
                    .opacity(opacity * slot.opacity),
            );
            self.slots.push(
                FxSlot::default()
                    .scale(scale)
                    .clip(slot.instance.clip, slot.instance.fade),
            );
        }

        let key = frame.device_key();
        if self
            .cache
            .as_ref()
            .is_none_or(|c| c.device != key || c.format != frame.format)
        {
            let cache = frame.pipeline_cache();
            self.cache = Some(Cache {
                device: key,
                format: frame.format,
                renderer: FxRenderer::with_pipeline_cache(
                    frame.device,
                    frame.format,
                    FxOptions { dither: true },
                    cache.as_ref(),
                ),
            });
        }
        let fx = &mut self.cache.as_mut().unwrap().renderer;
        let compiled = fx.compiled_pipeline_count();
        let (device, queue) = (frame.device, frame.queue);
        fx.add_format(device, frame.ui.layer_format());
        fx.set_srgb_blend(frame.srgb_blend());
        fx.prepare_with_encoder(
            device,
            queue,
            frame.encoder,
            &FxFrame {
                viewport: [frame.size.0, frame.size.1],
                scale: 1.,
                layers: &self.layers,
                backdrop: None,
                sources: &[],
            },
            &self.slots,
        );
        frame.prepare_ui();
        frame
            .ui
            .draw_with_backdrop(frame.encoder, frame.target, clear, &mut |phase, site| {
                let Ok(index) = self.indices.binary_search(&site.index) else {
                    return;
                };
                match phase {
                    EffectPhase::Backdrop(encoder) => {
                        if let Some(backdrop) = site.backdrop {
                            fx.blur_backdrop(device, queue, encoder, backdrop, index);
                        }
                    }
                    EffectPhase::Draw(pass) => {
                        fx.draw_layer_in(pass, site.format, site.origin, index)
                    }
                }
            });
        if fx.compiled_pipeline_count() != compiled {
            frame.note_pipeline_compiled();
        }
    }
}
