use std::f32::consts::TAU;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, ICONINFO};

use crate::telemetry::SharedState;

const TRAY_UID: u32 = 1001;
const SIZE: i32 = 32;
static TRAY_RUNNING: AtomicBool = AtomicBool::new(false);

fn copy_wide_tip(dst: &mut [u16], text: &str) {
    dst.fill(0);
    let mut i = 0;
    for u in text.encode_utf16() {
        if i + 1 >= dst.len() {
            break;
        }
        dst[i] = u;
        i += 1;
    }
}

/// Renders a 32x32 ARGB HICON where blue liquid fills up to `cpu_pct`% with a gentle wave.
unsafe fn render_wave_icon(cpu_pct: f32, phase: f32) -> HICON {
    let pct = (cpu_pct / 100.0).clamp(0.03, 1.0);
    let w = SIZE;
    let h = SIZE;

    let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h, // top-down
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        biSizeImage: 0,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };

    let mut bits_ptr: *mut std::ffi::c_void = null_mut();
    let hdc = unsafe { CreateCompatibleDC(null_mut()) };
    let hbm_color: HBITMAP =
        unsafe { CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, null_mut(), 0) };
    if hbm_color.is_null() || bits_ptr.is_null() {
        unsafe { DeleteDC(hdc) };
        return null_mut();
    }

    let pixels = unsafe { std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (w * h) as usize) };
    let base_water_y = (h as f32 - 2.0) - pct * (h as f32 - 4.0);
    let amp = if pct > 0.96 || pct < 0.04 { 0.8 } else { 2.1 };

    let r = 6.0f32;
    let cx_min = r;
    let cx_max = w as f32 - 1.0 - r;
    let cy_min = r;
    let cy_max = h as f32 - 1.0 - r;

    for y in 0..h {
        let fy = y as f32;
        for x in 0..w {
            let fx = x as f32;

            // Rounded rect signed distance
            let dx = if fx < cx_min {
                cx_min - fx
            } else if fx > cx_max {
                fx - cx_max
            } else {
                0.0
            };
            let dy = if fy < cy_min {
                cy_min - fy
            } else if fy > cy_max {
                fy - cy_max
            } else {
                0.0
            };
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = (y * w + x) as usize;

            if dist > r + 0.5 {
                pixels[idx] = 0x0000_0000; // fully transparent outside
                continue;
            }

            // Border stroke (subtle bright cyan/blue rim)
            if dist >= r - 1.1 || y == 0 || y == h - 1 || x == 0 || x == w - 1 {
                pixels[idx] = 0xD8_60_CD_FF; // ARGB border
                continue;
            }

            // Dual sine wave for natural water sloshing
            let wave = (fx * 0.30 + phase).sin() * amp
                + (fx * 0.16 - phase * 1.4).cos() * (amp * 0.45);
            let water_y = base_water_y + wave;

            if fy >= water_y {
                // Depth-based blue gradient (brighter crest on top)
                let depth = ((fy - water_y) / (h as f32)).clamp(0.0, 1.0);
                let is_crest = (fy - water_y) < 1.6;
                let (a, red, green, blue) = if is_crest {
                    (245u32, 145u32, 224u32, 255u32)
                } else {
                    let red = (32.0 + (1.0 - depth) * 32.0) as u32;
                    let green = (130.0 + (1.0 - depth) * 70.0) as u32;
                    let blue = (225.0 + (1.0 - depth) * 30.0) as u32;
                    (220u32, red, green, blue)
                };
                pixels[idx] = (a << 24) | (red << 16) | (green << 8) | blue;
            } else {
                // Transparent free area
                pixels[idx] = 0x0000_0000;
            }
        }
    }

    // Empty mask bitmap (alpha channel in 32-bit DIB drives transparency)
    let mask_bytes = vec![0u8; ((w * h) / 8) as usize];
    let hbm_mask = unsafe { CreateBitmap(w, h, 1, 1, mask_bytes.as_ptr() as *const _) };

    let ii = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let hicon = unsafe { CreateIconIndirect(&ii) };

    unsafe {
        if !hbm_mask.is_null() {
            DeleteObject(hbm_mask as _);
        }
        DeleteObject(hbm_color as _);
        DeleteDC(hdc);
    }
    hicon
}

pub fn start_tray_icon(hwnd_raw: isize, state: Arc<SharedState>) {
    TRAY_RUNNING.store(true, Ordering::SeqCst);
    std::thread::spawn(move || {
        let hwnd = hwnd_raw as HWND;
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_ICON | NIF_TIP;

        let mut phase: f32 = 0.0;
        let mut last_icon = unsafe { render_wave_icon(0.0, phase) };
        nid.hIcon = last_icon;
        copy_wide_tip(&mut nid.szTip, "RsTskMgr\nЗагрузка...");
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &nid);
        }

        while TRAY_RUNNING.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(180));
            if !TRAY_RUNNING.load(Ordering::SeqCst) {
                break;
            }
            phase = (phase + 0.34) % TAU;

            let (cpu, ram, disk, gpu, net_mbps) = {
                let guard = state.latest_snapshot.read().unwrap();
                if let Some(snap) = &*guard {
                    let s = &snap.summary;
                    let d_act = snap.history_60s.last().map(|p| p.disk_active).unwrap_or(0.0);
                    let net = ((s.total_rx_bps + s.total_tx_bps) as f64 * 8.0) / 1_000_000.0;
                    (
                        s.cpu_usage,
                        s.mem_percent,
                        d_act,
                        if s.gpu.available {
                            s.gpu.utilization_percent
                        } else {
                            0.0
                        },
                        net,
                    )
                } else {
                    (0.0, 0.0, 0.0, 0.0, 0.0)
                }
            };

            let new_icon = unsafe { render_wave_icon(cpu, phase) };
            if !new_icon.is_null() {
                nid.hIcon = new_icon;
                let tip = format!(
                    "RsTskMgr\nЦП: {:.0}% | ОЗУ: {:.0}%\nДиск: {:.0}% | ГП: {:.0}%\nСеть: {:.1} Мбит/с",
                    cpu, ram, disk, gpu, net_mbps
                );
                copy_wide_tip(&mut nid.szTip, &tip);
                unsafe {
                    Shell_NotifyIconW(NIM_MODIFY, &nid);
                    if !last_icon.is_null() {
                        DestroyIcon(last_icon);
                    }
                }
                last_icon = new_icon;
            }
        }
        unsafe {
            if !last_icon.is_null() {
                DestroyIcon(last_icon);
            }
        }
    });
}

pub fn remove_tray_icon(hwnd_raw: isize) {
    TRAY_RUNNING.store(false, Ordering::SeqCst);
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd_raw as HWND;
    nid.uID = TRAY_UID;
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}
