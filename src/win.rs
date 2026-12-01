//! The Windows side: starting things, seeing what runs, the file picker,
//! shortcuts and the autostart entry.

use base64::Engine;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn com_init() {
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    // SAFETY: plain per-thread COM initialisation; repeated calls are harmless.
    unsafe { CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as _) };
}

/// Start an exe, URL (steam://...) or shell: path the way Explorer would,
/// including the UAC prompt for games that need admin.
pub fn shell_open(target: &str, args: &str, dir: Option<&Path>) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    com_init();
    let (t, a, op) = (wide(target), wide(args), wide("open"));
    let d = dir.map(|d| wide(&d.to_string_lossy()));
    // SAFETY: every string is NUL-terminated and outlives the call.
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            t.as_ptr(),
            if args.is_empty() { std::ptr::null() } else { a.as_ptr() },
            d.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()),
            SW_SHOWNORMAL,
        )
    } as isize;
    if r <= 32 {
        return Err(format!("Windows couldn't start {target} (error {r})"));
    }
    Ok(())
}

/// Root folders of the fixed drives (C:\, D:\, ...): no "insert a disk" prompts.
pub fn fixed_drives() -> Vec<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const DRIVE_FIXED: u32 = 3;
    // SAFETY: no arguments.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        // SAFETY: NUL-terminated root path.
        .filter(|r| unsafe { GetDriveTypeW(wide(r).as_ptr()) } == DRIVE_FIXED)
        .map(PathBuf::from)
        .collect()
}

/// Every running process's exe, lowercase with backslashes. `cache` keeps
/// paths between calls (keyed by pid and exe name, so a reused pid misses).
pub fn running_exes(cache: &mut HashMap<(u32, String), String>) -> Vec<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: a process snapshot we close below.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    let mut alive = std::collections::HashSet::new();
    // SAFETY: zeroed POD with its size set, as Process32FirstW requires.
    let mut pe: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snap, &mut pe) };
    while ok != 0 {
        let n = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
        let id = (pe.th32ProcessID, String::from_utf16_lossy(&pe.szExeFile[..n]));
        alive.insert(id.clone());
        cache.entry(id).or_insert_with_key(|(pid, _)| {
            // SAFETY: the handle is checked and closed; buffer length is passed.
            unsafe {
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, *pid);
                if h.is_null() {
                    return String::new();
                }
                let mut buf = [0u16; 1024];
                let mut len = buf.len() as u32;
                let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
                CloseHandle(h);
                if ok == 0 {
                    return String::new();
                }
                String::from_utf16_lossy(&buf[..len as usize]).to_lowercase()
            }
        });
        ok = unsafe { Process32NextW(snap, &mut pe) };
    }
    unsafe { CloseHandle(snap) };
    cache.retain(|k, _| alive.contains(k));
    cache.values().filter(|p| !p.is_empty()).cloned().collect()
}

/// The standard Open dialog for an .exe, .lnk or .url (links not followed).
pub fn pick_file(owner: isize) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
        OFN_NODEREFERENCELINKS, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    com_init();
    let filter: Vec<u16> = "Games and shortcuts (*.exe, *.lnk, *.url)\0*.exe;*.lnk;*.url\0All files\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title = wide("Add a record to Platter");
    let mut buf = vec![0u16; 4096];
    // SAFETY: zeroed POD filled in below; all pointers outlive the call.
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner as _;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER | OFN_NODEREFERENCELINKS;
    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

/// A hidden PowerShell running `script` (inputs go in as environment
/// variables, so nothing needs quoting). Errors come back as one plain
/// "ERR: ..." line instead of CLIXML.
fn ps_command(script: &str, env: &[(&str, &str)]) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let full = format!(
        "[Console]::OutputEncoding = [Text.Encoding]::UTF8\n$ErrorActionPreference = 'Stop'\n$ProgressPreference = 'SilentlyContinue'\ntry {{\n{script}\n}} catch {{ 'ERR: ' + $_.Exception.Message; exit 1 }}"
    );
    let utf16: Vec<u8> = full.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut c = std::process::Command::new("powershell.exe");
    c.args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
        .arg(base64::engine::general_purpose::STANDARD.encode(utf16))
        .creation_flags(CREATE_NO_WINDOW);
    for (k, v) in env {
        c.env(k, v);
    }
    c
}

/// Run a PowerShell script, handing each output line to `on_line` as it
/// arrives (for jobs that report progress).
pub fn powershell_lines(script: &str, env: &[(&str, &str)], mut on_line: impl FnMut(&str)) -> Result<(), String> {
    use std::io::BufRead;
    let mut child = ps_command(script, env)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let out = child.stdout.take().ok_or("PowerShell gave no output")?;
    for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
        on_line(line.trim());
    }
    child.wait().map_err(|e| e.to_string())?;
    Ok(())
}

/// Run a PowerShell script and return its output. Used for the WScript.Shell
/// shortcut object.
fn powershell(script: &str, env: &[(&str, &str)]) -> Result<String, String> {
    let out = ps_command(script, env).output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        let err = stdout.lines().find_map(|l| l.strip_prefix("ERR: ")).unwrap_or("PowerShell failed");
        return Err(err.trim().to_string());
    }
    Ok(stdout)
}

/// A .lnk's target, arguments, working folder and icon file.
pub fn resolve_lnk(path: &Path) -> Result<[String; 4], String> {
    let out = powershell(
        "$s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:PL_PATH)\n$s.TargetPath; $s.Arguments; $s.WorkingDirectory; $s.IconLocation",
        &[("PL_PATH", &path.to_string_lossy())],
    )?;
    let mut lines = out.lines().map(|l| l.trim().to_string());
    Ok(std::array::from_fn(|_| lines.next().unwrap_or_default()))
}

/// Make shortcuts in `folder` (a .NET SpecialFolder name: Desktop, Programs),
/// optionally inside `sub`. Each item: name + url, or name + target/args/dir;
/// icon optional. Returns the files written.
pub fn make_shortcuts(items: &serde_json::Value, folder: &str, sub: &str) -> Result<Vec<String>, String> {
    const SCRIPT: &str = r#"
$dir = [Environment]::GetFolderPath($env:PL_WHERE)
if ($env:PL_SUB) { $dir = Join-Path $dir $env:PL_SUB; [IO.Directory]::CreateDirectory($dir) | Out-Null }
$sh = New-Object -ComObject WScript.Shell
foreach ($i in (ConvertFrom-Json $env:PL_ITEMS)) {
  $name = ($i.name -replace '[\\/:*?"<>|]', '').Trim()
  if ($i.url) {
    $p = [IO.Path]::Combine($dir, "$name.url")
    $body = "[InternetShortcut]`r`nURL=$($i.url)`r`n"
    if ($i.icon) { $body += "IconFile=$($i.icon)`r`nIconIndex=0`r`n" }
    [IO.File]::WriteAllText($p, $body)
  } else {
    $p = [IO.Path]::Combine($dir, "$name.lnk")
    $s = $sh.CreateShortcut($p)
    $s.TargetPath = $i.target
    $s.Arguments = $i.args
    if ($i.dir) { $s.WorkingDirectory = $i.dir }
    if ($i.icon) { $s.IconLocation = "$($i.icon),0" }
    $s.Save()
  }
  $p
}"#;
    let out = powershell(
        SCRIPT,
        &[("PL_ITEMS", &items.to_string()), ("PL_WHERE", folder), ("PL_SUB", sub)],
    )?;
    Ok(out.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
}

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

pub fn autostart() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN)
        .and_then(|k| k.get_value::<String, _>("Platter"))
        .is_ok()
}

/// Start with Windows as just the mini player.
pub fn set_autostart(on: bool) -> Result<(), String> {
    let (k, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(RUN)
        .map_err(|e| e.to_string())?;
    let r = if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        k.set_value("Platter", &format!("\"{}\" --mini", exe.display()))
    } else {
        match k.delete_value("Platter") {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    };
    r.map_err(|e| e.to_string())
}
