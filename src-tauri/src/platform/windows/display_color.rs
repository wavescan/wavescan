//! Read-only display metadata for automatic game-window capture.
//! DXGI identifies the active output color space; Windows CCD supplies SDR white.
//! Adapted from Mugen HDR Capture (9cc7efbc). No desktop capture or display writes.
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SDR_WHITE_LEVEL,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_NOT_FOUND, IDXGIFactory1, IDXGIOutput6,
};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow};
use windows::core::Interface;

use super::hwnd_from_id;
use crate::Error;
use crate::traits::{CaptureColorMode, MAX_HDR_WHITE_NITS, MIN_HDR_WHITE_NITS, WindowId};

fn unavailable(reason: &str) -> Error {
    Error::CaptureFailed(format!(
        "Automatic display color detection: {reason}. Select manual HDR or SDR in Settings."
    ))
}

fn white_nits(raw: u32) -> Option<u32> {
    // Windows 1000 = 80 nits. Round to the integer supported by the session curve.
    // Fail explicitly for values outside the supported range.
    let n = (u64::from(raw) * 80 + 500) / 1000;
    (u64::from(MIN_HDR_WHITE_NITS)..=u64::from(MAX_HDR_WHITE_NITS))
        .contains(&n)
        .then(|| u32::try_from(n).ok())
        .flatten()
}

fn system_reference(raw: u32) -> Result<u32, Error> {
    white_nits(raw).ok_or_else(|| {
        unavailable(&format!(
            "Windows SDR white outside {MIN_HDR_WHITE_NITS}–{MAX_HDR_WHITE_NITS} nits. \
             Try a custom reference white in Automatic mode"
        ))
    })
}

fn name(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|&x| x == 0).unwrap_or(buf.len())])
}

/// Reads Windows SDR reference white for a GDI display name; errors if unavailable or ambiguous.
fn read_white(device_name: &str) -> Result<u32, Error> {
    for _ in 0..4 {
        let (mut pc, mut mc) = (0_u32, 0_u32);
        // SAFETY: both count outputs are valid writable u32 values.
        let result =
            unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &raw mut pc, &raw mut mc) };
        if result != ERROR_SUCCESS || pc == 0 || mc == 0 || pc > 4096 || mc > 8192 {
            return Err(unavailable("active display paths unavailable"));
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); pc as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mc as usize];
        // SAFETY: arrays have the requested capacities and count pointers are writable.
        let result = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &raw mut pc,
                paths.as_mut_ptr(),
                &raw mut mc,
                modes.as_mut_ptr(),
                None,
            )
        };
        if result == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if result != ERROR_SUCCESS || pc as usize > paths.len() {
            return Err(unavailable("could not read active display paths"));
        }
        let mut found = None;
        for path in &paths[..pc as usize] {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = u32::try_from(std::mem::size_of_val(&source))
                .map_err(|_| unavailable("source size"))?;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            // SAFETY: source begins with the requested header and is correctly sized.
            if unsafe { DisplayConfigGetDeviceInfo(&raw mut source.header) } != 0 {
                return Err(unavailable("could not identify an active display source"));
            }
            if !name(&source.viewGdiDeviceName).eq_ignore_ascii_case(device_name) {
                continue;
            }
            let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
            white.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL;
            white.header.size = u32::try_from(std::mem::size_of_val(&white))
                .map_err(|_| unavailable("white size"))?;
            white.header.adapterId = path.targetInfo.adapterId;
            white.header.id = path.targetInfo.id;
            // SAFETY: white begins with the requested header and is correctly sized.
            if unsafe { DisplayConfigGetDeviceInfo(&raw mut white.header) } != 0 {
                return Err(unavailable("Windows SDR white unavailable"));
            }
            let n = system_reference(white.SDRWhiteLevel)?;
            if found.is_some_and(|prev| prev != n) {
                return Err(unavailable("cloned displays disagree on SDR white"));
            }
            found = Some(n);
        }
        return found.ok_or_else(|| unavailable("game monitor not found in active display paths"));
    }
    Err(unavailable("display topology kept changing"))
}

fn hdr_reference(
    custom: Option<u32>,
    system_white: impl FnOnce() -> Result<u32, Error>,
) -> Result<u32, Error> {
    match custom {
        Some(nits) => Ok(nits.clamp(MIN_HDR_WHITE_NITS, MAX_HDR_WHITE_NITS)),
        None => system_white(),
    }
}

/// Resolves the window's display color mode and HDR white, or errors with manual fallback guidance.
pub(super) fn resolve(
    window: WindowId,
    custom_white: Option<u32>,
) -> Result<(CaptureColorMode, Option<u32>), Error> {
    // SAFETY: HWND is a window identifier from our window finder; no monitor means failure.
    let monitor = unsafe { MonitorFromWindow(hwnd_from_id(window), MONITOR_DEFAULTTONULL) };
    if monitor.0.is_null() {
        return Err(unavailable("game has no monitor"));
    }
    // SAFETY: DXGI factory creation and enumeration only query OS metadata.
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(|_| unavailable("DXGI unavailable"))?;
    for a in 0..64 {
        // SAFETY: factory is live; out-of-range enumeration returns an error.
        let adapter = match unsafe { factory.EnumAdapters1(a) } {
            Ok(x) => x,
            Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(_) => return Err(unavailable("adapter enumeration failed")),
        };
        for o in 0..64 {
            // SAFETY: adapter is live; out-of-range enumeration returns an error.
            let output = match unsafe { adapter.EnumOutputs(o) } {
                Ok(x) => x,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(_) => return Err(unavailable("output enumeration failed")),
            };
            // SAFETY: output is live.
            let desc = unsafe { output.GetDesc() }
                .map_err(|_| unavailable("output description unavailable"))?;
            if desc.Monitor != monitor {
                continue;
            }
            let output6: IDXGIOutput6 = output
                .cast()
                .map_err(|_| unavailable("DXGI color metadata unavailable"))?;
            // SAFETY: output6 is a live DXGI interface.
            let desc = unsafe { output6.GetDesc1() }
                .map_err(|_| unavailable("output color space unavailable"))?;
            if !desc.AttachedToDesktop.as_bool() || desc.Monitor != monitor {
                return Err(unavailable("game monitor changed"));
            }
            let resolved = match desc.ColorSpace {
                DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709 => (CaptureColorMode::Sdr, None),
                DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
                | DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709 => (
                    CaptureColorMode::Hdr,
                    Some(hdr_reference(custom_white, || {
                        read_white(&name(&desc.DeviceName))
                    })?),
                ),
                _ => return Err(unavailable("unsupported output color space")),
            };
            // SAFETY: HWND comes from the window finder; this only queries OS state.
            let current_monitor =
                unsafe { MonitorFromWindow(hwnd_from_id(window), MONITOR_DEFAULTTONULL) };
            // SAFETY: factory is a live DXGI interface; this only checks its validity.
            let factory_current = unsafe { factory.IsCurrent() }.as_bool();
            if current_monitor != monitor || !factory_current {
                return Err(unavailable("display topology changed; restart capture"));
            }
            return Ok(resolved);
        }
    }
    Err(unavailable("game monitor not found in DXGI"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::windows::id_from_hwnd;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
    };
    use windows::core::w;

    #[test]
    fn windows_resolves_a_real_window_or_offers_manual_capture() {
        // SAFETY: STATIC is a built-in window class, both strings are NUL-terminated,
        // and no optional handles or creation data are supplied. The window is hidden.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Wavescan display metadata test"),
                WS_POPUP,
                0,
                0,
                100,
                100,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let result = resolve(id_from_hwnd(hwnd), None);
        // SAFETY: this thread created the window above and destroys it exactly once.
        unsafe { DestroyWindow(hwnd) }.unwrap();

        match result {
            Ok((CaptureColorMode::Sdr, None)) => {}
            Ok((CaptureColorMode::Hdr, Some(nits))) => {
                assert!((MIN_HDR_WHITE_NITS..=MAX_HDR_WHITE_NITS).contains(&nits));
            }
            Err(Error::CaptureFailed(message)) => {
                assert!(message.contains("Select manual HDR or SDR"));
            }
            other => panic!("unexpected display resolution: {other:?}"),
        }
    }

    #[test]
    fn windows_white_lookup_returns_a_reference_or_manual_fallback() {
        // Exercise the CCD lookup even when resolve selects SDR on the CI runner.
        // DISPLAY1 is the usual primary GDI device, but headless runners may lack it.
        match read_white(r"\\.\DISPLAY1") {
            Ok(nits) => assert!((MIN_HDR_WHITE_NITS..=MAX_HDR_WHITE_NITS).contains(&nits)),
            Err(Error::CaptureFailed(message)) => {
                assert!(message.contains("Select manual HDR or SDR"));
            }
            other => panic!("unexpected SDR white result: {other:?}"),
        }
    }

    #[test]
    fn explicit_reference_does_not_need_system_white() {
        assert_eq!(
            hdr_reference(Some(350), || Err(unavailable("test"))).unwrap(),
            350
        );
        assert_eq!(hdr_reference(None, || Ok(280)).unwrap(), 280);
        assert!(hdr_reference(None, || Err(unavailable("test"))).is_err());
        assert_eq!(hdr_reference(Some(500), || Ok(280)).unwrap(), 480);
    }

    #[test]
    fn windows_white_units() {
        assert_eq!(white_nits(1000), Some(80));
        assert_eq!(white_nits(2538), Some(203));
        assert_eq!(white_nits(3500), Some(280));
        assert_eq!(white_nits(5000), Some(400));
        assert_eq!(white_nits(5125), Some(410));
        assert_eq!(white_nits(6000), Some(480));
        assert_eq!(white_nits(6013), None);
        assert_eq!(white_nits(0), None);
        assert_eq!(white_nits(u32::MAX), None);
    }

    #[test]
    fn unsupported_system_white_suggests_a_custom_reference() {
        let error = system_reference(6013).unwrap_err();
        assert!(error.to_string().contains("custom reference white"));
    }

    #[test]
    fn source_name_stops_at_nul() {
        assert_eq!(name(&[65, 66, 0, 67]), "AB");
    }
}
