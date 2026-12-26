//! What a program is called and what its icon looks like, read once per exe and kept.

use std::{
    collections::HashMap,
    ffi::c_void,
    path::Path,
    sync::{Arc, LazyLock, Mutex, OnceLock},
};

use gpui::RenderImage;
use image::{Frame, RgbaImage};
use windows::{
    Win32::{
        Foundation::SIZE,
        Graphics::Gdi::*,
        Storage::FileSystem::*,
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, w},
};

use super::nt;

/// Icons are drawn at 17 to 28 px. 48 px stays sharp up to 200 % scaling on the process list.
const ICON_SIZE: i32 = 48;

#[derive(Default)]
pub struct Exe {
    pub path: String,
    /// `FileDescription` in the program's own language, or the file name.
    pub name: Arc<str>,
    pub company: String,
    icon: OnceLock<Option<Icon>>,
    /// Set for Store apps, whose exe files carry no icon.
    app_id: OnceLock<String>,
}

pub type Icon = Arc<RenderImage>;

/// GPUI takes straight-alpha BGRA, which is what GDI delivers.
fn icon_from(size: u32, bgra: Vec<u8>) -> Option<Icon> {
    let frame = Frame::new(RgbaImage::from_raw(size, size, bgra)?);
    Some(Arc::new(RenderImage::new(smallvec::smallvec![frame])))
}

static CACHE: LazyLock<Mutex<HashMap<String, Arc<Exe>>>> = LazyLock::new(Default::default);

pub fn lookup(path: &str) -> Arc<Exe> {
    if let Some(exe) = CACHE.lock().unwrap().get(path) {
        return exe.clone();
    }
    let version = VersionInfo::read(path);
    let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let description = version.as_ref().and_then(|v| v.string("FileDescription"));
    let name = description.filter(|d| !d.to_ascii_lowercase().ends_with(".exe")).unwrap_or(stem);
    let company = version.as_ref().and_then(|v| v.string("CompanyName")).unwrap_or_default();
    let exe = Arc::new(Exe { path: path.into(), name: name.into(), company, ..Default::default() });
    CACHE.lock().unwrap().entry(path.into()).or_insert(exe).clone()
}

/// Reads several exe files at once, so that the first process list appears with real names.
pub fn preload(mut paths: Vec<String>) {
    paths.sort_unstable();
    paths.dedup();
    let workers = 4;
    std::thread::scope(|scope| {
        for chunk in paths.chunks(paths.len().div_ceil(workers).max(1)) {
            scope.spawn(move || chunk.iter().for_each(|path| drop(lookup(path))));
        }
    });
}

impl Exe {
    /// A Store app that is known by its id and not by a path.
    pub fn store(app_id: &str, name: &str) -> Self {
        let exe = Self { name: name.into(), ..Default::default() };
        exe.set_app_id(app_id.into());
        exe
    }

    pub fn file_name(&self) -> &str {
        self.path.rsplit('\\').next().unwrap_or(&self.path)
    }

    pub fn set_app_id(&self, id: String) {
        self.app_id.set(id).ok();
    }

    pub fn app_id(&self) -> Option<&str> {
        self.app_id.get().map(String::as_str)
    }

    /// The icon if it has been loaded already.
    pub fn loaded_icon(&self) -> Option<Icon> {
        self.icon.get()?.clone()
    }

    pub fn icon_is_loaded(&self) -> bool {
        self.icon.get().is_some()
    }

    /// Slow the first time. Call it off the UI thread.
    pub fn load_icon(&self) {
        self.icon.get_or_init(|| match self.app_id.get() {
            Some(id) => store_app_icon(id).or_else(|| exe_icon(&self.path)),
            None => exe_icon(&self.path),
        });
    }
}

/// `C:\Windows\explorer.exe` for `\Device\HarddiskVolume3\Windows\explorer.exe`.
pub fn dos_path(nt_path: &str) -> String {
    static DRIVES: OnceLock<Vec<(String, String)>> = OnceLock::new();
    let drives = DRIVES.get_or_init(|| {
        let mut drives = Vec::new();
        for letter in b'A'..=b'Z' {
            let drive = format!("{}:", letter as char);
            let mut target = [0u16; 512];
            let len = unsafe { QueryDosDeviceW(&HSTRING::from(&drive), Some(&mut target)) };
            if len > 0 {
                let end = target.iter().position(|&c| c == 0).unwrap_or(0);
                drives.push((String::from_utf16_lossy(&target[..end]) + "\\", drive + "\\"));
            }
        }
        drives
    });
    for (device, drive) in drives {
        if let Some(rest) = nt_path.strip_prefix(device.as_str()) {
            return format!("{drive}{rest}");
        }
    }
    if let Some(share) = nt_path.strip_prefix("\\Device\\Mup\\") {
        return format!("\\\\{share}");
    }
    nt_path.into()
}

pub fn path_of(pid: u32) -> Option<String> {
    nt::image_path(pid).filter(|p| p.starts_with('\\')).map(|p| dos_path(&p))
}

struct VersionInfo {
    data: Vec<u8>,
    language: String,
}

impl VersionInfo {
    fn read(path: &str) -> Option<Self> {
        let path = HSTRING::from(path);
        // The neutral block is English for Windows components. Our own dictionary translates it.
        for flags in [FILE_VER_GET_NEUTRAL, FILE_VER_GET_LOCALISED] {
            let len = unsafe { GetFileVersionInfoSizeExW(flags, &path, &mut 0) };
            if len == 0 {
                continue;
            }
            let mut data = vec![0u8; len as usize];
            unsafe { GetFileVersionInfoExW(flags, &path, None, len, data.as_mut_ptr().cast()) }.ok()?;
            let mut info = Self { data, language: String::new() };
            let translation = info.query("\\VarFileInfo\\Translation").filter(|t| t.len() >= 4)?;
            info.language = format!("{:02x}{:02x}{:02x}{:02x}", translation[1], translation[0], translation[3], translation[2]);
            if info.string("FileDescription").is_some() {
                return Some(info);
            }
        }
        None
    }

    fn query(&self, key: &str) -> Option<&[u8]> {
        let (mut value, mut len) = (std::ptr::null_mut::<c_void>(), 0);
        let found = unsafe { VerQueryValueW(self.data.as_ptr().cast(), &HSTRING::from(key), &mut value, &mut len) };
        (found.as_bool() && !value.is_null() && len > 0).then(|| unsafe { std::slice::from_raw_parts(value.cast::<u8>(), len as usize) })
    }

    fn string(&self, name: &str) -> Option<String> {
        // Some programs name one language in the header and store their text under another.
        for language in [self.language.as_str(), "040904b0", "040904e4", "000004b0"] {
            let key = format!("\\StringFileInfo\\{language}\\{name}");
            // For strings the length counts UTF-16 units.
            let Some(value) = self.query(&key) else { continue };
            let text = unsafe { std::slice::from_raw_parts(value.as_ptr().cast::<u16>(), value.len()) };
            let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
            let text = String::from_utf16_lossy(&text[..end]).trim().to_owned();
            if !text.is_empty() {
                return Some(text);
            }
        }
        None
    }
}

fn exe_icon(path: &str) -> Option<Icon> {
    let mut name = [0u16; 260];
    for (slot, unit) in name[..259].iter_mut().zip(path.encode_utf16()) {
        *slot = unit;
    }
    let mut icons = [HICON::default()];
    let found = unsafe { PrivateExtractIconsW(&name, 0, ICON_SIZE, ICON_SIZE, Some(&mut icons), None, 0) };
    if found == 0 || found == u32::MAX || icons[0].is_invalid() {
        return None;
    }
    let icon = icon_pixels(icons[0]);
    unsafe { DestroyIcon(icons[0]).ok() };
    icon
}

fn icon_pixels(icon: HICON) -> Option<Icon> {
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(icon, &mut info).ok()?;
        let color = bitmap_pixels(info.hbmColor);
        let mask = bitmap_pixels(info.hbmMask);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        let (size, mut pixels) = color?;
        if pixels.chunks_exact(4).all(|p| p[3] == 0) {
            // An old icon without an alpha channel: white in the mask means transparent.
            let (_, mask) = mask?;
            for (pixel, mask) in pixels.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
                pixel[3] = if mask[0] == 0 { 255 } else { 0 };
            }
        }
        icon_from(size, pixels)
    }
}

fn bitmap_pixels(bitmap: HBITMAP) -> Option<(u32, Vec<u8>)> {
    unsafe {
        let mut shape = BITMAP::default();
        if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut shape).cast())) == 0 {
            return None;
        }
        let size = shape.bmWidth;
        let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size, biHeight: -size, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut info = BITMAPINFO { bmiHeader: header, ..Default::default() };
        let mut pixels = vec![0u8; (size * size * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, bitmap, 0, size as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        (lines == size).then_some((size as u32, pixels))
    }
}

fn shell_item(app_id: &str) -> Option<IShellItem> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{app_id}")), None).ok()
    }
}

/// Name of a Store app as the Start menu shows it.
pub fn store_app_name(app_id: &str) -> Option<String> {
    unsafe {
        let name = shell_item(app_id)?.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let text = name.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(name.0.cast()));
        text.filter(|t| !t.is_empty())
    }
}

fn store_app_icon(app_id: &str) -> Option<Icon> {
    use windows::core::Interface;
    unsafe {
        let factory: IShellItemImageFactory = shell_item(app_id)?.cast().ok()?;
        let bitmap = factory.GetImage(SIZE { cx: ICON_SIZE, cy: ICON_SIZE }, SIIGBF_ICONONLY).ok()?;
        let pixels = bitmap_pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        let (size, mut pixels) = pixels?;
        for pixel in pixels.chunks_exact_mut(4) {
            let alpha = pixel[3] as u32;
            if alpha > 0 && alpha < 255 {
                pixel[..3].iter_mut().for_each(|c| *c = (*c as u32 * 255 / alpha).min(255) as u8);
            }
        }
        icon_from(size, pixels)
    }
}

/// Opens Explorer with the file selected.
pub fn reveal(path: &str) {
    let argument = HSTRING::from(format!("/select,\"{path}\""));
    unsafe { ShellExecuteW(None, w!("open"), w!("explorer.exe"), &argument, None, SW_SHOWNORMAL) };
}
