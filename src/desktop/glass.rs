//! Keep the blurred desktop in its own clipped visual below Rune's UI.
//! A DWM whole-window backdrop also paints outside the rounded frame.
use super::{Desktop, FRAME_RADIUS};
use rune::{Tx, WindowGeometry, raw_window_handle::RawWindowHandle};
use windows::{
    System::{DispatcherQueue, DispatcherQueueController},
    UI::{
        Composition::{
            CompositionRoundedRectangleGeometry, Compositor, Desktop::DesktopWindowTarget,
            SpriteVisual,
        },
        ViewManagement::UISettings,
    },
    Win32::{
        Foundation::HWND,
        Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute},
        System::WinRT::{
            Composition::ICompositorDesktopInterop, CreateDispatcherQueueController,
            DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
        },
    },
    core::{Interface, Result},
};
use windows_numerics::Vector2;

pub(super) struct Glass {
    target: DesktopWindowTarget,
    surface: SpriteVisual,
    mask: CompositionRoundedRectangleGeometry,
    compositor: Compositor,
    _queue: Option<DispatcherQueueController>,
}

impl Glass {
    fn attach(hwnd: HWND) -> Result<Self> {
        let enabled = 1i32;
        // SAFETY: the UI thread borrows this window from Rune for the call.
        // The attribute takes a four-byte BOOL and fails on older Windows.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                (&raw const enabled).cast(),
                size_of_val(&enabled) as u32,
            )?;
        }
        let queue = if DispatcherQueue::GetForCurrentThread().is_ok() {
            None
        } else {
            // SAFETY: winit has initialized COM. Bind the dispatcher to its
            // existing message loop without changing the apartment.
            Some(unsafe {
                CreateDispatcherQueueController(DispatcherQueueOptions {
                    dwSize: size_of::<DispatcherQueueOptions>() as u32,
                    threadType: DQTYPE_THREAD_CURRENT,
                    apartmentType: DQTAT_COM_NONE,
                })?
            })
        };
        let compositor = Compositor::new()?;
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        // SAFETY: Rune's composition_topmost option leaves the lower slot free.
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, false)? };
        let surface = compositor.CreateSpriteVisual()?;
        surface.SetBrush(&compositor.CreateHostBackdropBrush()?)?;
        let mask = compositor.CreateRoundedRectangleGeometry()?;
        surface.SetClip(&compositor.CreateGeometricClipWithGeometry(&mask)?)?;
        target.SetRoot(&surface)?;
        Ok(Self {
            target,
            surface,
            mask,
            compositor,
            _queue: queue,
        })
    }

    fn resize(&self, geometry: WindowGeometry) -> Result<()> {
        let (w, h) = geometry.physical_size;
        let size = Vector2::new(w as f32, h as f32);
        let r = FRAME_RADIUS * geometry.scale_factor as f32;
        self.mask.SetSize(size)?;
        self.mask.SetCornerRadius(Vector2::new(r, r))?;
        self.surface.SetSize(size)
    }
}

impl Drop for Glass {
    fn drop(&mut self) {
        let _ = self.target.SetRoot(None);
        let _ = self.target.Close();
        let _ = self.compositor.Close();
    }
}

pub(super) fn update(s: &mut Desktop, geometry: WindowGeometry, _: &mut Tx) -> bool {
    if geometry.physical_size.0 == 0 || geometry.physical_size.1 == 0 {
        return false;
    }
    let Some(window) = s.window.get() else {
        return false;
    };
    let was_active = s.glass.is_some();
    let result = window.with_raw_handle(|handle| -> Result<()> {
        let RawWindowHandle::Win32(win) = handle.as_raw() else {
            return Ok(());
        };
        if !UISettings::new()?.AdvancedEffectsEnabled()? {
            s.glass = None;
            return Ok(());
        }
        if s.glass.is_none() {
            s.glass = Some(Glass::attach(HWND(win.hwnd.get() as _))?);
        }
        if let Some(glass) = &s.glass {
            glass.resize(geometry)?;
        }
        Ok(())
    });
    if let Err(error) = result.and_then(|r| r.map_err(|e| e.to_string())) {
        tracing::warn!(%error, "Desktop blur unavailable");
        s.glass = None;
    }
    s.glass.is_some() != was_active
}
