use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    hash::{Hash, Hasher},
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, State, WindowEvent,
};

struct AppDatabase(PathBuf);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
struct AppBehavior {
    hide_to_tray_on_close: bool,
    start_on_system_start: bool,
    start_hidden: bool,
    skip_existing_system_fonts: bool,
}

impl Default for AppBehavior {
    fn default() -> Self {
        Self {
            hide_to_tray_on_close: false,
            start_on_system_start: false,
            start_hidden: false,
            skip_existing_system_fonts: true,
        }
    }
}

struct AppBehaviorState {
    settings_path: PathBuf,
    behavior: Mutex<AppBehavior>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AdobeApp {
    id: String,
    name: String,
    version: Option<String>,
    location: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct GoogleFontFamily {
    family: String,
    slug: String,
    category: String,
    popularity: u32,
    subsets: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct GoogleFontsCatalog {
    #[serde(rename = "familyMetadataList")]
    families: Vec<GoogleFontMetadata>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleFontMetadata {
    family: String,
    category: String,
    popularity: u32,
    is_open_source: bool,
    subsets: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct GitHubFontFile {
    name: String,
    path: String,
    #[serde(rename = "type")]
    entry_type: String,
    download_url: Option<String>,
}

struct GoogleFontsRoot(PathBuf);
struct FontshareFontsRoot(PathBuf);

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct FontshareFamily {
    family: String,
    slug: String,
    category: String,
    style_count: usize,
    designer: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FontRecord {
    id: String,
    face_index: i64,
    family: String,
    style: String,
    format: String,
    path: String,
    source: String,
    version: Option<String>,
    weight: i64,
    is_variable: bool,
    supports_arabic: bool,
    supports_latin: bool,
    is_activated: bool,
    modified_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FontRoot {
    id: String,
    path: String,
    font_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScanResult {
    root_id: String,
    fonts: Vec<FontRecord>,
    skipped_files: Vec<SkippedFile>,
    scanned_directories: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SkippedFile {
    path: String,
    reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ActivationResult {
    activated: usize,
    deactivated: usize,
    failed: Vec<SkippedFile>,
    skipped: Vec<SkippedFile>,
}

#[derive(Debug, Serialize)]
struct AppError {
    message: String,
}

impl From<String> for AppError {
    fn from(message: String) -> Self {
        Self { message }
    }
}

fn load_app_behavior(path: &Path) -> Result<AppBehavior, String> {
    if !path.exists() {
        return Ok(AppBehavior::default());
    }
    let bytes = fs::read(path).map_err(|error| {
        format!(
            "Could not read app behavior settings '{}': {error}",
            path.display()
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|error| {
        format!(
            "Could not parse app behavior settings '{}': {error}",
            path.display()
        )
    })
}

fn save_app_behavior(path: &Path, behavior: &AppBehavior) -> Result<(), String> {
    let data = serde_json::to_vec_pretty(behavior)
        .map_err(|error| format!("Could not encode app behavior settings: {error}"))?;
    fs::write(path, data).map_err(|error| {
        format!(
            "Could not save app behavior settings '{}': {error}",
            path.display()
        )
    })
}

#[cfg(windows)]
fn set_windows_startup(enabled: bool, start_hidden: bool) -> Result<(), String> {
    use winreg::{
        enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE},
        RegKey,
    };

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let value_name = "FontMasterPro";
    if enabled {
        let (run_key, _) = hkcu
            .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
            .map_err(|error| format!("Could not open the Windows startup registry key: {error}"))?;
        let executable = std::env::current_exe()
            .map_err(|error| format!("Could not determine FontMaster executable path: {error}"))?;
        let hidden_arg = if start_hidden { " --hidden" } else { "" };
        let command = format!("\"{}\"{hidden_arg}", executable.display());
        run_key
            .set_value(value_name, &command)
            .map_err(|error| format!("Could not register FontMaster at startup: {error}"))?;
    } else {
        let run_key = match hkcu.open_subkey_with_flags(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
            KEY_READ | KEY_WRITE,
        ) {
            Ok(key) => key,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                return Err(format!(
                    "Could not open the Windows startup registry key: {error}"
                ));
            }
        };
        if let Err(error) = run_key.delete_value(value_name) {
            if error.kind() != std::io::ErrorKind::NotFound {
                return Err(format!("Could not remove FontMaster from startup: {error}"));
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn set_windows_startup(enabled: bool, start_hidden: bool) -> Result<(), String> {
    let home = std::env::var_os("HOME")
        .ok_or_else(|| "HOME directory is not available on macOS".to_owned())?;
    let agents_dir = PathBuf::from(home).join("Library").join("LaunchAgents");
    let plist_path = agents_dir.join("com.rusumstudio.fonts.plist");
    if enabled {
        fs::create_dir_all(&agents_dir)
            .map_err(|error| format!("Could not create macOS LaunchAgents folder: {error}"))?;
        let executable = std::env::current_exe()
            .map_err(|error| format!("Could not determine RUSUM FONTS executable path: {error}"))?;
        let hidden_xml = if start_hidden {
            "\n        <string>--hidden</string>"
        } else {
            ""
        };
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n    <key>Label</key>\n    <string>com.rusumstudio.fonts</string>\n    <key>ProgramArguments</key>\n    <array>\n        <string>{}</string>{}\n    </array>\n    <key>RunAtLoad</key>\n    <true/>\n</dict>\n</plist>\n",
            executable.display(),
            hidden_xml
        );
        fs::write(&plist_path, plist)
            .map_err(|error| format!("Could not write macOS LaunchAgent plist: {error}"))?;
    } else if plist_path.exists() {
        fs::remove_file(&plist_path)
            .map_err(|error| format!("Could not remove macOS LaunchAgent plist: {error}"))?;
    }
    Ok(())
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn set_windows_startup(_enabled: bool, _start_hidden: bool) -> Result<(), String> {
    Err("System startup is supported on Windows and macOS".to_owned())
}

#[tauri::command]
fn get_app_behavior(state: State<'_, AppBehaviorState>) -> Result<AppBehavior, AppError> {
    state
        .behavior
        .lock()
        .map(|behavior| behavior.clone())
        .map_err(|error| AppError::from(format!("App settings are unavailable: {error}")))
}

#[tauri::command]
fn set_app_behavior(
    app: AppHandle,
    state: State<'_, AppBehaviorState>,
    behavior: AppBehavior,
) -> Result<AppBehavior, AppError> {
    set_windows_startup(behavior.start_on_system_start, behavior.start_hidden)
        .map_err(AppError::from)?;
    save_app_behavior(&state.settings_path, &behavior).map_err(AppError::from)?;
    *state
        .behavior
        .lock()
        .map_err(|error| AppError::from(format!("App settings are unavailable: {error}")))? =
        behavior.clone();

    if let Some(tray) = app.tray_by_id("fontmaster-tray") {
        tray.set_visible(behavior.hide_to_tray_on_close || behavior.start_hidden)
            .map_err(|error| {
                AppError::from(format!("Could not update the system tray icon: {error}"))
            })?;
    }
    Ok(behavior)
}

#[tauri::command]
fn list_adobe_apps() -> Result<Vec<AdobeApp>, AppError> {
    list_adobe_apps_impl().map_err(AppError::from)
}

fn list_adobe_apps_impl() -> Result<Vec<AdobeApp>, String> {
    let mut apps: Vec<AdobeApp> = Vec::new();
    #[cfg(windows)]
    let mut seen_names = HashSet::new();

    #[cfg(windows)]
    {
        use winreg::{
            enums::{
                HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
            },
            RegKey,
        };

        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
                let key = RegKey::predef(root).open_subkey_with_flags(
                    "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
                    KEY_READ | view,
                );
                let key = match key {
                    Ok(key) => key,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => {
                        return Err(format!(
                            "Could not read installed applications registry: {error}"
                        ));
                    }
                };
                let entries = key.enum_keys();
                for entry in entries {
                    let entry_name = entry.map_err(|error| {
                        format!("Could not enumerate installed applications: {error}")
                    })?;
                    let entry =
                        key.open_subkey_with_flags(entry_name, KEY_READ)
                            .map_err(|error| {
                                format!("Could not read installed application details: {error}")
                            })?;
                    let name: String = match entry.get_value("DisplayName") {
                        Ok(name) => name,
                        Err(_) => continue,
                    };
                    let publisher: String = entry.get_value("Publisher").unwrap_or_default();
                    if !name.to_lowercase().contains("adobe")
                        && !publisher.to_lowercase().contains("adobe")
                    {
                        continue;
                    }
                    let normalized_name = name.to_lowercase();
                    if normalized_name.contains("genuine")
                        || normalized_name.contains("uninstall")
                        || !seen_names.insert(normalized_name)
                    {
                        continue;
                    }
                    let version: Option<String> = entry.get_value("DisplayVersion").ok();
                    let location: Option<String> = entry.get_value("InstallLocation").ok();
                    apps.push(AdobeApp {
                        id: format!(
                            "{}:{}",
                            name.to_lowercase(),
                            version.as_deref().unwrap_or_default()
                        ),
                        name,
                        version,
                        location: location.filter(|path| !path.trim().is_empty()),
                    });
                }
            }
        }
    }

    #[cfg(windows)]
    for variable in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
        let Some(program_files) = std::env::var_os(variable) else {
            continue;
        };
        let adobe_root = PathBuf::from(program_files).join("Adobe");
        let entries = match fs::read_dir(&adobe_root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(format!(
                    "Could not scan Adobe application folder '{}': {error}",
                    adobe_root.display()
                ));
            }
        };
        for entry in entries {
            let entry = entry
                .map_err(|error| format!("Could not read Adobe application folder: {error}"))?;
            if !entry.path().is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.to_lowercase().contains("genuine") || !seen_names.insert(name.to_lowercase()) {
                continue;
            }
            apps.push(AdobeApp {
                id: name.to_lowercase(),
                name,
                version: None,
                location: Some(entry.path().to_string_lossy().into_owned()),
            });
        }
    }

    apps.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()));
    Ok(apps)
}

#[tauri::command]
async fn list_google_fonts() -> Result<Vec<GoogleFontFamily>, AppError> {
    tauri::async_runtime::spawn_blocking(list_google_fonts_impl)
        .await
        .map_err(|error| AppError::from(format!("Google Fonts catalog worker failed: {error}")))?
        .map_err(AppError::from)
}

fn google_fonts_http_client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent("FontMasterPro/0.1 (Google Fonts catalog)")
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|error| format!("Could not create Google Fonts network client: {error}"))
}

fn list_google_fonts_impl() -> Result<Vec<GoogleFontFamily>, String> {
    let response = google_fonts_http_client()?
        .get("https://fonts.google.com/metadata/fonts")
        .send()
        .map_err(|error| format!("Could not reach the Google Fonts catalog: {error}"))?
        .error_for_status()
        .map_err(|error| format!("Google Fonts catalog request failed: {error}"))?;
    let bytes = response
        .bytes()
        .map_err(|error| format!("Could not read the Google Fonts catalog: {error}"))?;
    if bytes.len() > 20 * 1024 * 1024 {
        return Err("Google Fonts catalog response exceeded the 20 MiB safety limit".to_owned());
    }
    let catalog_text = std::str::from_utf8(&bytes)
        .map_err(|error| format!("Google Fonts catalog is not valid UTF-8: {error}"))?;
    parse_google_fonts_catalog(catalog_text)
}

fn google_font_slug(family: &str) -> String {
    family
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn parse_google_fonts_catalog(catalog_text: &str) -> Result<Vec<GoogleFontFamily>, String> {
    let catalog_text = catalog_text
        .trim_start()
        .trim_start_matches(")]}'")
        .trim_start();
    let catalog: GoogleFontsCatalog = serde_json::from_str(catalog_text)
        .map_err(|error| format!("Could not parse Google Fonts catalog: {error}"))?;
    let mut families = catalog
        .families
        .into_iter()
        .filter(|family| family.is_open_source)
        .filter_map(|family| {
            let slug = google_font_slug(&family.family);
            (!slug.is_empty()).then_some(GoogleFontFamily {
                family: family.family,
                slug,
                category: family.category,
                popularity: family.popularity,
                subsets: family.subsets,
            })
        })
        .collect::<Vec<_>>();
    families.sort_by_key(|family| family.popularity);
    Ok(families)
}

#[tauri::command]
async fn install_google_font(
    slug: String,
    database: State<'_, AppDatabase>,
    google_fonts_root: State<'_, GoogleFontsRoot>,
) -> Result<ScanResult, AppError> {
    if slug.is_empty()
        || slug.len() > 100
        || !slug
            .chars()
            .all(|character| character.is_ascii_lowercase() || character.is_ascii_digit())
    {
        return Err(AppError::from(
            "Invalid Google Fonts family identifier".to_owned(),
        ));
    }
    let database_path = database.0.clone();
    let fonts_root = google_fonts_root.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        install_google_font_impl(database_path, fonts_root, slug)
    })
    .await
    .map_err(|error| AppError::from(format!("Google font download worker failed: {error}")))?
}

fn install_google_font_impl(
    database_path: PathBuf,
    fonts_root: PathBuf,
    slug: String,
) -> Result<ScanResult, AppError> {
    let api_url = format!("https://api.github.com/repos/google/fonts/contents/ofl/{slug}");
    let response = google_fonts_http_client()
        .map_err(AppError::from)?
        .get(&api_url)
        .send()
        .map_err(|error| AppError::from(format!("Could not reach Google Fonts files: {error}")))?
        .error_for_status()
        .map_err(|error| {
            AppError::from(format!(
                "Google Fonts files for '{slug}' are unavailable: {error}"
            ))
        })?;
    let files: Vec<GitHubFontFile> = response.json().map_err(|error| {
        AppError::from(format!("Could not read Google font file list: {error}"))
    })?;
    let download_prefix =
        format!("https://raw.githubusercontent.com/google/fonts/main/ofl/{slug}/");
    let font_files = files
        .iter()
        .filter(|file| {
            file.entry_type == "file"
                && Path::new(&file.name)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("ttf"))
                && Path::new(&file.name)
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy() == file.name)
        })
        .collect::<Vec<_>>();
    if font_files.is_empty() {
        return Err(AppError::from(format!(
            "Google Fonts did not provide installable TTF files for '{slug}'"
        )));
    }
    let license = files
        .iter()
        .find(|file| file.name.eq_ignore_ascii_case("OFL.txt"))
        .or_else(|| {
            files
                .iter()
                .find(|file| file.name.eq_ignore_ascii_case("LICENSE.txt"))
        })
        .ok_or_else(|| {
            AppError::from(format!("No open-source license was provided for '{slug}'"))
        })?;
    let client = google_fonts_http_client().map_err(AppError::from)?;
    let mut downloads = Vec::with_capacity(font_files.len() + 1);
    for file in font_files.into_iter().chain(std::iter::once(license)) {
        let url = file.download_url.as_deref().ok_or_else(|| {
            AppError::from(format!(
                "Google Fonts did not provide a download URL for '{}'",
                file.name
            ))
        })?;
        if !url.starts_with(&download_prefix) || file.path.contains("..") {
            return Err(AppError::from(format!(
                "Refusing an unexpected Google Fonts download URL for '{}'",
                file.name
            )));
        }
        let response = client
            .get(url)
            .send()
            .map_err(|error| {
                AppError::from(format!("Could not download '{}': {error}", file.name))
            })?
            .error_for_status()
            .map_err(|error| {
                AppError::from(format!("Could not download '{}': {error}", file.name))
            })?;
        if response
            .content_length()
            .is_some_and(|length| length > 64 * 1024 * 1024)
        {
            return Err(AppError::from(format!(
                "Google font file '{}' exceeds the 64 MiB limit",
                file.name
            )));
        }
        let content = response.bytes().map_err(|error| {
            AppError::from(format!(
                "Could not read downloaded file '{}': {error}",
                file.name
            ))
        })?;
        if content.len() > 64 * 1024 * 1024 {
            return Err(AppError::from(format!(
                "Google font file '{}' exceeds the 64 MiB limit",
                file.name
            )));
        }
        downloads.push((file.name.clone(), content.to_vec()));
    }

    let family_directory = fonts_root.join(&slug);
    fs::create_dir_all(&family_directory).map_err(|error| {
        AppError::from(format!(
            "Could not create Google Fonts folder '{}': {error}",
            family_directory.display()
        ))
    })?;
    for (name, content) in downloads {
        fs::write(family_directory.join(name), content).map_err(|error| {
            AppError::from(format!(
                "Could not save Google font in '{}': {error}",
                family_directory.display()
            ))
        })?;
    }
    add_font_folder_impl(database_path, fonts_root.to_string_lossy().into_owned())
}

#[tauri::command]
async fn list_fontshare_fonts() -> Result<Vec<FontshareFamily>, AppError> {
    tauri::async_runtime::spawn_blocking(list_fontshare_fonts_impl)
        .await
        .map_err(|error| AppError::from(format!("Fontshare catalog worker failed: {error}")))?
        .map_err(AppError::from)
}

fn list_fontshare_fonts_impl() -> Result<Vec<FontshareFamily>, String> {
    let response = google_fonts_http_client()?
        .get("https://api.fontshare.com/v2/fonts?offset=0&limit=200")
        .send()
        .map_err(|error| format!("Could not reach the Fontshare catalog: {error}"))?
        .error_for_status()
        .map_err(|error| format!("Fontshare catalog request failed: {error}"))?;
    let bytes = response
        .bytes()
        .map_err(|error| format!("Could not read the Fontshare catalog: {error}"))?;
    if bytes.len() > 20 * 1024 * 1024 {
        return Err("Fontshare catalog response exceeded the 20 MiB safety limit".to_owned());
    }
    let root: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Could not parse Fontshare catalog: {error}"))?;
    let items = root
        .get("fonts")
        .and_then(|v| v.as_array())
        .or_else(|| root.as_array())
        .ok_or_else(|| "Unexpected Fontshare catalog format".to_owned())?;

    let mut families = Vec::with_capacity(items.len());
    for item in items {
        let slug = item
            .get("slug")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        let family = item
            .get("name")
            .or_else(|| item.get("family_name"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_owned();
        if slug.is_empty() || family.is_empty() {
            continue;
        }
        let category = item
            .get("category")
            .and_then(|v| v.as_str())
            .unwrap_or("Display")
            .trim()
            .to_owned();
        let style_count = item
            .get("styles")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        let designer = item
            .get("designers")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|d| d.get("name").or(Some(d)))
            .and_then(|v| v.as_str())
            .or_else(|| {
                item.get("foundry")
                    .and_then(|f| f.get("name").or(Some(f)))
                    .and_then(|v| v.as_str())
            })
            .unwrap_or("Indian Type Foundry")
            .trim()
            .to_owned();
        families.push(FontshareFamily {
            family,
            slug,
            category,
            style_count,
            designer,
        });
    }
    Ok(families)
}

#[tauri::command]
async fn install_fontshare_font(
    slug: String,
    database: State<'_, AppDatabase>,
    fontshare_root: State<'_, FontshareFontsRoot>,
) -> Result<ScanResult, AppError> {
    if slug.is_empty()
        || slug.len() > 100
        || !slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(AppError::from("Invalid Fontshare family identifier".to_owned()));
    }
    let database_path = database.0.clone();
    let fonts_root = fontshare_root.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        install_fontshare_font_impl(database_path, fonts_root, slug)
    })
    .await
    .map_err(|error| AppError::from(format!("Fontshare download worker failed: {error}")))?
}

fn collect_extracted_fontshare_files(
    dir: &Path,
    otfs: &mut Vec<PathBuf>,
    ttfs: &mut Vec<PathBuf>,
    licenses: &mut Vec<PathBuf>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name_lower = entry.file_name().to_string_lossy().to_lowercase();
        if name_lower == "__macosx" || name_lower.starts_with("._") {
            continue;
        }
        if path.is_dir() {
            // Skip web-only folders so we install crisp desktop OTF/TTF files
            if name_lower == "web" || name_lower == "woff" || name_lower == "woff2" {
                continue;
            }
            collect_extracted_fontshare_files(&path, otfs, ttfs, licenses);
        } else if path.is_file() {
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if ext == "otf" {
                otfs.push(path);
            } else if ext == "ttf" {
                ttfs.push(path);
            } else if name_lower.contains("license") || name_lower.ends_with(".txt") {
                licenses.push(path);
            }
        }
    }
}

fn install_fontshare_font_impl(
    database_path: PathBuf,
    fonts_root: PathBuf,
    slug: String,
) -> Result<ScanResult, AppError> {
    let download_url = format!("https://api.fontshare.com/v2/fonts/download/{slug}");
    let client = google_fonts_http_client().map_err(AppError::from)?;
    let response = client
        .get(&download_url)
        .send()
        .map_err(|error| AppError::from(format!("Could not reach Fontshare download for '{slug}': {error}")))?
        .error_for_status()
        .map_err(|error| AppError::from(format!("Fontshare download failed for '{slug}': {error}")))?;
    if response
        .content_length()
        .is_some_and(|length| length > 64 * 1024 * 1024)
    {
        return Err(AppError::from(format!(
            "Fontshare archive for '{slug}' exceeds the 64 MiB safety limit"
        )));
    }
    let bytes = response
        .bytes()
        .map_err(|error| AppError::from(format!("Could not read Fontshare archive for '{slug}': {error}")))?;
    if bytes.len() > 64 * 1024 * 1024 {
        return Err(AppError::from(format!(
            "Fontshare archive for '{slug}' exceeds the 64 MiB safety limit"
        )));
    }

    fs::create_dir_all(&fonts_root).map_err(|error| {
        AppError::from(format!(
            "Could not create Fontshare folder '{}': {error}",
            fonts_root.display()
        ))
    })?;

    let tmp_zip = fonts_root.join(format!(".tmp-{slug}.zip"));
    let staging_dir = fonts_root.join(format!(".staging-{slug}"));
    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    fs::create_dir_all(&staging_dir).map_err(|error| {
        AppError::from(format!("Could not create Fontshare staging folder: {error}"))
    })?;
    fs::write(&tmp_zip, &bytes).map_err(|error| {
        AppError::from(format!("Could not write Fontshare archive: {error}"))
    })?;

    let mut cmd = std::process::Command::new("tar");
    cmd.arg("-xf").arg(&tmp_zip).arg("-C").arg(&staging_dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd.output().map_err(|error| {
        let _ = fs::remove_file(&tmp_zip);
        let _ = fs::remove_dir_all(&staging_dir);
        AppError::from(format!("Could not extract Fontshare archive: {error}"))
    })?;
    let _ = fs::remove_file(&tmp_zip);
    if !output.status.success() {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(AppError::from(format!(
            "Fontshare archive extraction failed for '{slug}'"
        )));
    }

    let mut otfs = Vec::new();
    let mut ttfs = Vec::new();
    let mut licenses = Vec::new();
    collect_extracted_fontshare_files(&staging_dir, &mut otfs, &mut ttfs, &mut licenses);

    // Prefer OTF desktop files if available, otherwise TTF (avoids installing duplicate OTF+TTF of the same weights!)
    let chosen_fonts = if !otfs.is_empty() { otfs } else { ttfs };
    if chosen_fonts.is_empty() {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(AppError::from(format!(
            "Fontshare archive for '{slug}' did not contain desktop OTF/TTF font files"
        )));
    }

    let family_directory = fonts_root.join(&slug);
    fs::create_dir_all(&family_directory).map_err(|error| {
        let _ = fs::remove_dir_all(&staging_dir);
        AppError::from(format!(
            "Could not create Fontshare family folder '{}': {error}",
            family_directory.display()
        ))
    })?;

    for src in chosen_fonts.into_iter().chain(licenses.into_iter().take(2)) {
        if let Some(fname) = src.file_name() {
            let _ = fs::copy(&src, family_directory.join(fname));
        }
    }
    let _ = fs::remove_dir_all(&staging_dir);

    add_font_folder_impl(database_path, fonts_root.to_string_lossy().into_owned())
}

fn ensure_google_fonts_root(database_path: &Path, fonts_root: &Path) -> Result<(), String> {
    fs::create_dir_all(fonts_root).map_err(|error| {
        format!(
            "Could not create managed Google Fonts folder '{}': {error}",
            fonts_root.display()
        )
    })?;
    let root_path = fs::canonicalize(fonts_root)
        .map_err(|error| format!("Could not resolve Google Fonts folder: {error}"))?
        .to_string_lossy()
        .into_owned();
    let connection = connect(database_path)?;
    connection
        .execute(
            "INSERT INTO font_roots (id, path) VALUES (?1, ?2)
             ON CONFLICT(path) DO NOTHING",
            params![root_path, root_path],
        )
        .map_err(|error| format!("Could not register Google Fonts folder: {error}"))?;
    Ok(())
}

fn connect(path: &Path) -> Result<Connection, String> {
    let connection = Connection::open(path).map_err(|error| error.to_string())?;
    connection
        .execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS font_roots (
                id TEXT PRIMARY KEY,
                path TEXT NOT NULL UNIQUE COLLATE NOCASE,
                added_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
             );
             CREATE TABLE IF NOT EXISTS fonts (
                id TEXT PRIMARY KEY,
                family TEXT NOT NULL,
                style TEXT NOT NULL,
                format TEXT NOT NULL,
                path TEXT NOT NULL,
                face_index INTEGER NOT NULL,
                root_id TEXT REFERENCES font_roots(id) ON DELETE CASCADE,
                source TEXT NOT NULL,
                version TEXT,
                weight INTEGER NOT NULL,
                is_variable INTEGER NOT NULL,
                supports_arabic INTEGER NOT NULL,
                supports_latin INTEGER NOT NULL,
                modified_at INTEGER NOT NULL,
                scanned_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                UNIQUE(path, face_index)
             );
             CREATE INDEX IF NOT EXISTS idx_fonts_family ON fonts(family COLLATE NOCASE);
             CREATE INDEX IF NOT EXISTS idx_fonts_language ON fonts(supports_arabic, supports_latin);
             CREATE TABLE IF NOT EXISTS font_activations (
                font_id TEXT PRIMARY KEY REFERENCES fonts(id) ON DELETE CASCADE,
                registry_name TEXT NOT NULL,
                installed_path TEXT NOT NULL,
                source_path TEXT NOT NULL,
                activated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
             );
             CREATE TABLE IF NOT EXISTS collections (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
             );
             CREATE TABLE IF NOT EXISTS collection_fonts (
                collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
                font_id TEXT NOT NULL REFERENCES fonts(id) ON DELETE CASCADE,
                added_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                PRIMARY KEY(collection_id, font_id)
             );",
        )
        .map_err(|error| error.to_string())?;
    let has_root_id = {
        let mut statement = connection
            .prepare("PRAGMA table_info(fonts)")
            .map_err(|error| error.to_string())?;
        let columns = statement
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        columns.iter().any(|column| column == "root_id")
    };
    if !has_root_id {
        connection
            .execute(
                "ALTER TABLE fonts ADD COLUMN root_id TEXT REFERENCES font_roots(id) ON DELETE CASCADE",
                [],
            )
            .map_err(|error| error.to_string())?;
    }
    Ok(connection)
}

#[tauri::command]
async fn list_fonts(database: State<'_, AppDatabase>) -> Result<Vec<FontRecord>, AppError> {
    let database_path = database.0.clone();
    tauri::async_runtime::spawn_blocking(move || list_fonts_impl(database_path))
        .await
        .map_err(|error| AppError::from(format!("Font query worker failed: {error}")))?
}

fn list_fonts_impl(database_path: PathBuf) -> Result<Vec<FontRecord>, AppError> {
    let connection = connect(&database_path).map_err(AppError::from)?;
    let mut statement = connection
        .prepare(
            "SELECT f.id, f.face_index, f.family, f.style, f.format, f.path, r.path,
                    f.version, f.weight, f.is_variable, f.supports_arabic, f.supports_latin,
                    f.modified_at, EXISTS(
                        SELECT 1 FROM font_activations a
                        JOIN fonts activated_font ON activated_font.id = a.font_id
                        WHERE a.font_id = f.id
                           OR (f.format IN ('TTC', 'OTC')
                               AND activated_font.path = f.path
                               AND activated_font.format IN ('TTC', 'OTC'))
                    )
             FROM fonts f JOIN font_roots r ON r.id = f.root_id
             ORDER BY f.family COLLATE NOCASE, f.style COLLATE NOCASE",
        )
        .map_err(|error| AppError::from(error.to_string()))?;
    let rows = statement
        .query_map([], |row| {
            Ok(FontRecord {
                id: row.get(0)?,
                face_index: row.get(1)?,
                family: row.get(2)?,
                style: row.get(3)?,
                format: row.get(4)?,
                path: row.get(5)?,
                source: row.get(6)?,
                version: row.get(7)?,
                weight: row.get(8)?,
                is_variable: row.get::<_, i64>(9)? != 0,
                supports_arabic: row.get::<_, i64>(10)? != 0,
                supports_latin: row.get::<_, i64>(11)? != 0,
                modified_at: row.get(12)?,
                is_activated: row.get::<_, i64>(13)? != 0,
            })
        })
        .map_err(|error| AppError::from(error.to_string()))?;

    rows.map(|row| row.map_err(|error| AppError::from(error.to_string())))
        .collect()
}

#[tauri::command]
async fn list_font_roots(database: State<'_, AppDatabase>) -> Result<Vec<FontRoot>, AppError> {
    let database_path = database.0.clone();
    tauri::async_runtime::spawn_blocking(move || list_font_roots_impl(database_path))
        .await
        .map_err(|error| AppError::from(format!("Font folder query failed: {error}")))?
}

fn list_font_roots_impl(database_path: PathBuf) -> Result<Vec<FontRoot>, AppError> {
    let connection = connect(&database_path).map_err(AppError::from)?;
    let mut statement = connection
        .prepare(
            "SELECT r.id, r.path, COUNT(f.id)
             FROM font_roots r LEFT JOIN fonts f ON f.root_id = r.id
             GROUP BY r.id ORDER BY r.added_at, r.path COLLATE NOCASE",
        )
        .map_err(|error| AppError::from(error.to_string()))?;
    let rows = statement
        .query_map([], |row| {
            Ok(FontRoot {
                id: row.get(0)?,
                path: row.get(1)?,
                font_count: row.get::<_, i64>(2)? as usize,
            })
        })
        .map_err(|error| AppError::from(error.to_string()))?;
    rows.map(|row| row.map_err(|error| AppError::from(error.to_string())))
        .collect()
}

#[tauri::command]
async fn add_font_folder(
    path: String,
    database: State<'_, AppDatabase>,
) -> Result<ScanResult, AppError> {
    let database_path = database.0.clone();
    tauri::async_runtime::spawn_blocking(move || add_font_folder_impl(database_path, path))
        .await
        .map_err(|error| AppError::from(format!("Font folder scan worker failed: {error}")))?
}

fn add_font_folder_impl(database_path: PathBuf, path: String) -> Result<ScanResult, AppError> {
    let canonical_path = fs::canonicalize(&path).map_err(|error| {
        AppError::from(format!(
            "Could not open selected font folder '{path}': {error}"
        ))
    })?;
    if !canonical_path.is_dir() {
        return Err(AppError::from(
            "The selected font location is not a folder".to_owned(),
        ));
    }
    let root_path = canonical_path.to_string_lossy().into_owned();
    let connection = connect(&database_path).map_err(AppError::from)?;
    connection
        .execute(
            "INSERT INTO font_roots (id, path) VALUES (?1, ?2)
             ON CONFLICT(path) DO NOTHING",
            params![root_path, root_path],
        )
        .map_err(|error| AppError::from(error.to_string()))?;
    let root_id = connection
        .query_row(
            "SELECT id FROM font_roots WHERE path = ?1 COLLATE NOCASE",
            [&root_path],
            |row| row.get::<_, String>(0),
        )
        .map_err(|error| AppError::from(error.to_string()))?;
    drop(connection);
    scan_font_folder_impl(database_path, root_id)
}

#[tauri::command]
async fn rescan_font_folder(
    root_id: String,
    database: State<'_, AppDatabase>,
) -> Result<ScanResult, AppError> {
    let database_path = database.0.clone();
    tauri::async_runtime::spawn_blocking(move || scan_font_folder_impl(database_path, root_id))
        .await
        .map_err(|error| AppError::from(format!("Font folder scan worker failed: {error}")))?
}

#[tauri::command]
async fn remove_font_folder(
    root_id: String,
    database: State<'_, AppDatabase>,
) -> Result<(), AppError> {
    let database_path = database.0.clone();
    tauri::async_runtime::spawn_blocking(move || remove_font_folder_impl(database_path, root_id))
        .await
        .map_err(|error| AppError::from(format!("Font folder removal worker failed: {error}")))?
}

fn remove_font_folder_impl(database_path: PathBuf, root_id: String) -> Result<(), AppError> {
    let connection = connect(&database_path).map_err(AppError::from)?;
    let active_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM font_activations a JOIN fonts f ON f.id = a.font_id
             WHERE f.root_id = ?1",
            [&root_id],
            |row| row.get(0),
        )
        .map_err(|error| AppError::from(error.to_string()))?;
    if active_count > 0 {
        return Err(AppError::from(
            "Deactivate fonts from this folder before removing it from the library".to_owned(),
        ));
    }
    let changed = connection
        .execute("DELETE FROM font_roots WHERE id = ?1", [&root_id])
        .map_err(|error| AppError::from(error.to_string()))?;
    if changed == 0 {
        return Err(AppError::from("Font folder was not found".to_owned()));
    }
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FontPreview {
    format: String,
    data_base64: String,
}

#[tauri::command]
async fn get_font_preview(
    font_id: String,
    database: State<'_, AppDatabase>,
) -> Result<FontPreview, AppError> {
    let database_path = database.0.clone();
    tauri::async_runtime::spawn_blocking(move || get_font_preview_impl(database_path, font_id))
        .await
        .map_err(|error| AppError::from(format!("Font preview worker failed: {error}")))?
}

fn get_font_preview_impl(database_path: PathBuf, font_id: String) -> Result<FontPreview, AppError> {
    let connection = connect(&database_path).map_err(AppError::from)?;
    let (path, face_index, root_path): (String, i64, String) = connection
        .query_row(
            "SELECT f.path, f.face_index, r.path
             FROM fonts f JOIN font_roots r ON r.id = f.root_id WHERE f.id = ?1",
            [&font_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(|error| AppError::from(format!("Font was not found in your folders: {error}")))?;
    let path = validated_font_path(&path, &root_path)?;
    let extension = Path::new(&path)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(extension.as_str(), "ttf" | "otf") {
        return Err(AppError::from(
            "Live preview currently supports TTF and OTF files. TTC/OTC collection preview is not available yet."
                .to_owned(),
        ));
    }

    const MAX_PREVIEW_SIZE: u64 = 24 * 1024 * 1024;
    let metadata = fs::metadata(&path).map_err(|error| error.to_string())?;
    if metadata.len() > MAX_PREVIEW_SIZE {
        return Err(AppError::from(
            "This font is too large for the in-app preview (24 MiB limit)".to_owned(),
        ));
    }
    let bytes = fs::read(&path).map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_PREVIEW_SIZE {
        return Err(AppError::from(
            "This font grew beyond the 24 MiB preview limit".to_owned(),
        ));
    }
    ttf_parser::Face::parse(&bytes, face_index as u32)
        .map_err(|error| AppError::from(format!("Could not parse font face: {error:?}")))?;
    Ok(FontPreview {
        format: extension,
        data_base64: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes),
    })
}

fn validated_font_path(path: &str, root: &str) -> Result<PathBuf, AppError> {
    let canonical_root = fs::canonicalize(root)
        .map_err(|error| AppError::from(format!("Font folder is unavailable: {error}")))?;
    let canonical_font = fs::canonicalize(path)
        .map_err(|error| AppError::from(format!("Font file is unavailable: {error}")))?;
    if !canonical_font.starts_with(&canonical_root) || !canonical_font.is_file() {
        return Err(AppError::from(
            "Font file is no longer inside its selected folder".to_owned(),
        ));
    }
    Ok(canonical_font)
}

#[tauri::command]
async fn activate_fonts(
    font_ids: Vec<String>,
    notify: Option<bool>,
    skip_existing_system_fonts: Option<bool>,
    database: State<'_, AppDatabase>,
) -> Result<ActivationResult, AppError> {
    if font_ids.is_empty() {
        return Err(AppError::from(
            "Select at least one font to activate".to_owned(),
        ));
    }
    let database_path = database.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        activate_fonts_impl(
            database_path,
            font_ids,
            notify.unwrap_or(true),
            skip_existing_system_fonts.unwrap_or(true),
        )
    })
    .await
    .map_err(|error| AppError::from(format!("Font activation worker failed: {error}")))?
}

fn activate_fonts_impl(
    database_path: PathBuf,
    font_ids: Vec<String>,
    notify: bool,
    skip_existing_system_fonts: bool,
) -> Result<ActivationResult, AppError> {
    let connection = connect(&database_path).map_err(AppError::from)?;
    #[cfg(not(windows))]
    let _ = skip_existing_system_fonts;
    #[cfg(windows)]
    let (fonts_dir, font_key, mut installed_font_names) = {
        use winreg::{
            enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ},
            RegKey,
        };

        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| AppError::from("LOCALAPPDATA is not available".to_owned()))?;
        let fonts_dir = PathBuf::from(local_app_data)
            .join("Microsoft")
            .join("Windows")
            .join("Fonts");
        fs::create_dir_all(&fonts_dir).map_err(|error| {
            AppError::from(format!(
                "Could not create per-user Windows font folder: {error}"
            ))
        })?;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let font_key = hkcu
            .create_subkey("Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts")
            .map_err(|error| {
                AppError::from(format!("Could not open per-user font registry: {error}"))
            })?
            .0;
        let mut installed_font_names = HashSet::new();
        for root in [hkcu, RegKey::predef(HKEY_LOCAL_MACHINE)] {
            let key = match root.open_subkey_with_flags(
                "Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts",
                KEY_READ,
            ) {
                Ok(key) => key,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(AppError::from(format!(
                        "Could not read installed Windows fonts: {error}"
                    )));
                }
            };
            for entry in key.enum_values() {
                let (name, _) = entry.map_err(|error| {
                    AppError::from(format!(
                        "Could not enumerate installed Windows fonts: {error}"
                    ))
                })?;
                installed_font_names.extend(registry_font_name_aliases(&name));
            }
        }
        (fonts_dir, font_key, installed_font_names)
    };
    let mut result = ActivationResult {
        activated: 0,
        deactivated: 0,
        failed: Vec::new(),
        skipped: Vec::new(),
    };
    for font_id in font_ids {
        #[cfg(windows)]
        let activation = activate_font_impl(
            &connection,
            &font_id,
            &fonts_dir,
            &font_key,
            skip_existing_system_fonts,
            &mut installed_font_names,
        );
        #[cfg(not(windows))]
        let activation = activate_font_impl(&connection, &font_id);
        match activation {
            Ok(ActivationOutcome::AlreadyActive) => {}
            Ok(ActivationOutcome::SkippedExisting) => result.skipped.push(SkippedFile {
                path: font_id,
                reason: "A matching font is already installed in Windows".to_owned(),
            }),
            Ok(ActivationOutcome::Activated(count)) => result.activated += count,
            Err(error) => result.failed.push(SkippedFile {
                path: font_id,
                reason: error.message,
            }),
        }
    }
    if notify && result.activated > 0 {
        notify_windows_font_change();
    }
    Ok(result)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ActivationOutcome {
    Activated(usize),
    AlreadyActive,
    SkippedExisting,
}

fn is_font_collection(format: &str) -> bool {
    matches!(format.to_ascii_uppercase().as_str(), "TTC" | "OTC")
}

fn normalize_font_registry_name(name: &str) -> String {
    let without_master_suffix = name.split(" [FontMaster ").next().unwrap_or(name);
    let lowercase_name = without_master_suffix.to_ascii_lowercase();
    let without_type_suffix = [" (truetype)", " (opentype)", " (type 1)"]
        .iter()
        .find_map(|suffix| {
            lowercase_name
                .strip_suffix(suffix)
                .map(|_| &without_master_suffix[..without_master_suffix.len() - suffix.len()])
        })
        .unwrap_or(without_master_suffix);
    without_type_suffix
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn registry_font_name_aliases(name: &str) -> Vec<String> {
    std::iter::once(name)
        .chain(name.split('&'))
        .map(normalize_font_registry_name)
        .filter(|alias| !alias.is_empty())
        .collect()
}

fn registry_contains_font_family(
    installed_names: &HashSet<String>,
    family: &str,
    style: &str,
) -> bool {
    let family = normalize_font_registry_name(family);
    let style = normalize_font_registry_name(style);
    let family_and_style = format!("{family}{style}");
    installed_names.contains(&family_and_style)
        || installed_names.contains(&format!("{family_and_style}{family_and_style}"))
        || (matches!(style.as_str(), "regular" | "normal" | "book")
            && (installed_names.contains(&family)
                || installed_names.contains(&format!("{family}regular"))
                || installed_names.contains(&format!("{family}normal"))
                || (family.ends_with(&style) && installed_names.contains(&family))))
}

fn remember_font_family_style(installed_names: &mut HashSet<String>, family: &str, style: &str) {
    installed_names.insert(format!(
        "{}{}",
        normalize_font_registry_name(family),
        normalize_font_registry_name(style)
    ));
}

fn managed_registration_matches(value: &str, expected_path: &Path) -> bool {
    expected_path.is_file() && value.eq_ignore_ascii_case(&expected_path.to_string_lossy())
}

fn font_registration_name(family: &str, style: &str, format: &str, font_id: &str) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    font_id.to_lowercase().hash(&mut hasher);
    format!(
        "{family} {style} ({}) [FontMaster {:016x}]",
        if matches!(format, "OTF" | "OTC") {
            "OpenType"
        } else {
            "TrueType"
        },
        hasher.finish()
    )
}

#[cfg(target_os = "macos")]
fn activate_font_impl(
    connection: &Connection,
    font_id: &str,
) -> Result<ActivationOutcome, AppError> {
    let existing: Option<String> = connection
        .query_row(
            "SELECT installed_path FROM font_activations WHERE font_id = ?1",
            [font_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| AppError::from(error.to_string()))?;
    if let Some(installed) = existing {
        if Path::new(&installed).is_file() {
            return Ok(ActivationOutcome::AlreadyActive);
        }
    }

    let (source_path, family, style, format): (String, String, String, String) = connection
        .query_row(
            "SELECT path, family, style, format FROM fonts WHERE id = ?1",
            [font_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(|error| AppError::from(error.to_string()))?
        .ok_or_else(|| AppError::from(format!("Font '{font_id}' was not found in the library")))?;

    let src = PathBuf::from(&source_path);
    if !src.is_file() {
        return Err(AppError::from(format!(
            "Font file '{}' is missing on disk",
            src.display()
        )));
    }

    let home = std::env::var_os("HOME")
        .ok_or_else(|| AppError::from("HOME directory is not available on macOS".to_owned()))?;
    let mac_fonts_dir = PathBuf::from(home).join("Library").join("Fonts");
    fs::create_dir_all(&mac_fonts_dir).map_err(|error| {
        AppError::from(format!("Could not create ~/Library/Fonts folder: {error}"))
    })?;

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    font_id.to_lowercase().hash(&mut hasher);
    let file_name = src
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("font.ttf");
    let target_name = format!("RUSUM-{:012x}-{file_name}", hasher.finish() & 0xffffffffffff);
    let target_path = mac_fonts_dir.join(&target_name);

    fs::copy(&src, &target_path).map_err(|error| {
        AppError::from(format!(
            "Could not copy font into ~/Library/Fonts: {error}"
        ))
    })?;

    let reg_name = font_registration_name(&family, &style, &format, font_id);
    connection
        .execute(
            "INSERT OR REPLACE INTO font_activations (font_id, registry_name, installed_path, source_path) VALUES (?1, ?2, ?3, ?4)",
            params![font_id, reg_name, target_path.to_string_lossy().as_ref(), source_path],
        )
        .map_err(|error| AppError::from(error.to_string()))?;

    Ok(ActivationOutcome::Activated(1))
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn activate_font_impl(
    connection: &Connection,
    font_id: &str,
) -> Result<ActivationOutcome, AppError> {
    let _ = (connection, font_id);
    Err(AppError::from(
        "Per-user font activation is supported on Windows and macOS".to_owned(),
    ))
}

#[cfg(windows)]
fn activate_font_impl(
    connection: &Connection,
    font_id: &str,
    fonts_dir: &Path,
    font_key: &winreg::RegKey,
    skip_existing_system_fonts: bool,
    installed_font_names: &mut HashSet<String>,
) -> Result<ActivationOutcome, AppError> {
    {
        let (source_path, family, style, format, root_path): (
            String,
            String,
            String,
            String,
            String,
        ) = {
            let mut statement = connection
                .prepare_cached(
                    "SELECT f.path, f.family, f.style, f.format, r.path
                 FROM fonts f JOIN font_roots r ON r.id = f.root_id WHERE f.id = ?1",
                )
                .map_err(|error| AppError::from(error.to_string()))?;
            statement
                .query_row([font_id], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                })
                .map_err(|error| {
                    AppError::from(format!("Font is not in an added folder: {error}"))
                })?
        };
        let already_active: bool = {
            let mut statement = connection
                .prepare_cached("SELECT EXISTS(SELECT 1 FROM font_activations WHERE font_id = ?1)")
                .map_err(|error| AppError::from(error.to_string()))?;
            statement
                .query_row([font_id], |row| row.get::<_, i64>(0))
                .map_err(|error| AppError::from(error.to_string()))?
                != 0
        };
        if already_active {
            remember_font_family_style(installed_font_names, &family, &style);
            return Ok(ActivationOutcome::AlreadyActive);
        }
        if is_font_collection(&format) {
            return activate_font_collection_impl(
                connection,
                font_id,
                &source_path,
                &root_path,
                fonts_dir,
                font_key,
                skip_existing_system_fonts,
                installed_font_names,
            );
        }
        let source_path = validated_font_path(&source_path, &root_path)?
            .to_string_lossy()
            .into_owned();
        let registry_name = font_registration_name(&family, &style, &format, font_id);
        let installed_path = managed_font_install_path(&source_path, fonts_dir);
        let installed_path_text = installed_path.to_string_lossy().into_owned();
        let current_value = match font_key.get_value::<String, _>(&registry_name) {
            Ok(value) => Some(value),
            Err(error) if error.raw_os_error() == Some(2) => None,
            Err(error) => {
                return Err(AppError::from(format!(
                    "Could not check the font registry: {error}"
                )))
            }
        };
        if let Some(value) = current_value {
            if managed_registration_matches(&value, &installed_path) {
                connection
                    .execute(
                        "INSERT INTO font_activations (font_id, registry_name, installed_path, source_path)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![font_id, registry_name, installed_path_text, source_path],
                    )
                    .map_err(|error| {
                        AppError::from(format!(
                            "Could not recover the existing font activation state: {error}"
                        ))
                    })?;
                remember_font_family_style(installed_font_names, &family, &style);
                return Ok(ActivationOutcome::Activated(1));
            }
            return Err(AppError::from(format!(
                "Another font already uses the Windows registration name '{registry_name}'"
            )));
        }
        if skip_existing_system_fonts
            && registry_contains_font_family(installed_font_names, &family, &style)
        {
            return Ok(ActivationOutcome::SkippedExisting);
        }

        let created_copy = !installed_path.exists();
        if !created_copy {
            let owned_copy: bool = {
                let mut statement = connection
                    .prepare_cached(
                        "SELECT EXISTS(SELECT 1 FROM font_activations WHERE installed_path = ?1)",
                    )
                    .map_err(|error| AppError::from(error.to_string()))?;
                statement
                    .query_row([&installed_path_text], |row| row.get::<_, i64>(0))
                    .map_err(|error| AppError::from(error.to_string()))?
                    != 0
            };
            if !owned_copy {
                return Err(AppError::from(format!(
                    "Refusing to overwrite an existing font file: {installed_path_text}"
                )));
            }
        }
        if created_copy {
            fs::copy(&source_path, &installed_path).map_err(|error| {
                AppError::from(format!(
                    "Could not copy font into the per-user font folder: {error}"
                ))
            })?;
        }
        if let Err(error) = font_key.set_value(&registry_name, &installed_path_text) {
            if created_copy {
                fs::remove_file(&installed_path).map_err(|cleanup_error| {
                    AppError::from(format!(
                        "Could not register the font ({error}); managed copy cleanup failed: {cleanup_error}"
                    ))
                })?;
            }
            return Err(AppError::from(format!(
                "Could not register the font for this Windows user: {error}"
            )));
        }

        if let Err(error) = add_font_resource(&installed_path) {
            font_key
                .delete_value(&registry_name)
                .map_err(|rollback_error| {
                    AppError::from(format!(
                        "{error}; registry rollback failed: {rollback_error}"
                    ))
                })?;
            if created_copy {
                fs::remove_file(&installed_path).map_err(|cleanup_error| {
                    AppError::from(format!(
                        "{error}; managed copy cleanup failed: {cleanup_error}"
                    ))
                })?;
            }
            return Err(AppError::from(error));
        }

        if let Err(error) = connection.execute(
            "INSERT INTO font_activations (font_id, registry_name, installed_path, source_path)
             VALUES (?1, ?2, ?3, ?4)",
            params![font_id, registry_name, installed_path_text, source_path],
        ) {
            let mut rollback_errors = Vec::new();
            if let Err(rollback_error) = remove_font_resource(&installed_path) {
                rollback_errors.push(rollback_error);
            }
            if let Err(rollback_error) = font_key.delete_value(&registry_name) {
                rollback_errors.push(format!("registry rollback failed: {rollback_error}"));
            }
            if created_copy {
                if let Err(rollback_error) = fs::remove_file(&installed_path) {
                    rollback_errors.push(format!("managed copy cleanup failed: {rollback_error}"));
                }
            }
            if !rollback_errors.is_empty() {
                return Err(AppError::from(format!(
                    "Could not save activation state ({error}); {}",
                    rollback_errors.join("; ")
                )));
            }
            return Err(AppError::from(format!(
                "Could not save activation state: {error}"
            )));
        }
        remember_font_family_style(installed_font_names, &family, &style);
        Ok(ActivationOutcome::Activated(1))
    }
}

#[cfg(windows)]
fn managed_font_install_path(source_path: &str, fonts_dir: &Path) -> PathBuf {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    source_path.to_lowercase().hash(&mut hasher);
    let extension = Path::new(source_path)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("font")
        .to_ascii_lowercase();
    fonts_dir.join(format!("fontmaster-{:016x}.{extension}", hasher.finish()))
}

#[cfg(windows)]
fn activate_font_collection_impl(
    connection: &Connection,
    requested_font_id: &str,
    source_path: &str,
    root_path: &str,
    fonts_dir: &Path,
    font_key: &winreg::RegKey,
    skip_existing_system_fonts: bool,
    installed_font_names: &mut HashSet<String>,
) -> Result<ActivationOutcome, AppError> {
    let mut statement = connection
        .prepare(
            "SELECT id, family, style, format FROM fonts
             WHERE path = ?1 AND format IN ('TTC', 'OTC')
             ORDER BY face_index",
        )
        .map_err(|error| AppError::from(error.to_string()))?;
    let faces = statement
        .query_map([source_path], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(|error| AppError::from(error.to_string()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| AppError::from(error.to_string()))?;
    drop(statement);
    if faces.is_empty() || !faces.iter().any(|face| face.0 == requested_font_id) {
        return Err(AppError::from(
            "The font collection no longer has any indexed faces".to_owned(),
        ));
    }

    let active_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM font_activations
             WHERE font_id IN (
                 SELECT id FROM fonts WHERE path = ?1 AND format IN ('TTC', 'OTC')
             )",
            [source_path],
            |row| row.get(0),
        )
        .map_err(|error| AppError::from(error.to_string()))?;
    if active_count == faces.len() as i64 {
        for (_, family, style, _) in &faces {
            remember_font_family_style(installed_font_names, family, style);
        }
        return Ok(ActivationOutcome::AlreadyActive);
    }
    if active_count != 0 {
        return Err(AppError::from(
            "This font collection has inconsistent activation state; deactivate it and try again"
                .to_owned(),
        ));
    }

    let source_path = validated_font_path(source_path, root_path)?
        .to_string_lossy()
        .into_owned();
    let installed_path = managed_font_install_path(&source_path, fonts_dir);
    let installed_path_text = installed_path.to_string_lossy().into_owned();
    let registrations = faces
        .iter()
        .map(|(id, family, style, format)| (font_registration_name(family, style, format, id), id))
        .collect::<Vec<_>>();
    let mut existing_registration_names = HashSet::new();
    for (registry_name, _) in &registrations {
        match font_key.get_value::<String, _>(registry_name) {
            Ok(value) if managed_registration_matches(&value, &installed_path) => {
                existing_registration_names.insert(registry_name.as_str());
            }
            Ok(_) => {
                return Err(AppError::from(format!(
                    "Another font already uses the Windows registration name '{registry_name}'"
                )))
            }
            Err(error) if error.raw_os_error() == Some(2) => {}
            Err(error) => {
                return Err(AppError::from(format!(
                    "Could not check the font registry: {error}"
                )))
            }
        }
    }

    if existing_registration_names.len() == registrations.len() {
        record_collection_activations(
            connection,
            &registrations,
            &installed_path_text,
            &source_path,
        )?;
        for (_, family, style, _) in &faces {
            remember_font_family_style(installed_font_names, family, style);
        }
        return Ok(ActivationOutcome::Activated(faces.len()));
    }

    if existing_registration_names.is_empty()
        && skip_existing_system_fonts
        && faces.iter().any(|(_, family, style, _)| {
            registry_contains_font_family(installed_font_names, family, style)
        })
    {
        return Ok(ActivationOutcome::SkippedExisting);
    }

    let created_copy = !installed_path.exists();
    if !created_copy && existing_registration_names.is_empty() {
        return Err(AppError::from(format!(
            "Refusing to overwrite an existing font file: {installed_path_text}"
        )));
    }
    if created_copy {
        fs::copy(&source_path, &installed_path).map_err(|error| {
            AppError::from(format!(
                "Could not copy font collection into the per-user Windows font folder: {error}"
            ))
        })?;
    }
    let mut registered_names = Vec::new();
    for (registry_name, _) in &registrations {
        if existing_registration_names.contains(registry_name.as_str()) {
            continue;
        }
        if let Err(error) = font_key.set_value(registry_name, &installed_path_text) {
            let cleanup_errors = rollback_collection_registration(
                font_key,
                &registered_names,
                &installed_path,
                created_copy,
            );
            return Err(AppError::from(format!(
                "Could not register the font collection for this Windows user: {error}{}",
                rollback_error_suffix(&cleanup_errors)
            )));
        }
        registered_names.push(registry_name.clone());
    }

    if let Err(error) = add_font_resource(&installed_path) {
        let cleanup_errors = rollback_collection_registration(
            font_key,
            &registered_names,
            &installed_path,
            created_copy,
        );
        return Err(AppError::from(format!(
            "{error}{}",
            rollback_error_suffix(&cleanup_errors)
        )));
    }

    if let Err(error) = record_collection_activations(
        connection,
        &registrations,
        &installed_path_text,
        &source_path,
    ) {
        let mut rollback_errors = Vec::new();
        if let Err(rollback_error) = remove_font_resource(&installed_path) {
            rollback_errors.push(rollback_error);
        }
        rollback_errors.extend(rollback_collection_registration(
            font_key,
            &registered_names,
            &installed_path,
            created_copy,
        ));
        return Err(AppError::from(format!(
            "Could not save font collection activation state: {}{}",
            error.message,
            rollback_error_suffix(&rollback_errors)
        )));
    }

    for (_, family, style, _) in &faces {
        remember_font_family_style(installed_font_names, family, style);
    }
    Ok(ActivationOutcome::Activated(faces.len()))
}

#[cfg(windows)]
fn record_collection_activations(
    connection: &Connection,
    registrations: &[(String, &String)],
    installed_path: &str,
    source_path: &str,
) -> Result<(), AppError> {
    let transaction = connection
        .unchecked_transaction()
        .map_err(|error| AppError::from(error.to_string()))?;
    for (registry_name, font_id) in registrations {
        transaction
            .execute(
                "INSERT INTO font_activations (font_id, registry_name, installed_path, source_path)
                 VALUES (?1, ?2, ?3, ?4)",
                params![font_id, registry_name, installed_path, source_path],
            )
            .map_err(|error| AppError::from(error.to_string()))?;
    }
    transaction
        .commit()
        .map_err(|error| AppError::from(error.to_string()))
}

#[cfg(windows)]
fn rollback_collection_registration(
    font_key: &winreg::RegKey,
    registry_names: &[String],
    installed_path: &Path,
    remove_copy: bool,
) -> Vec<String> {
    let mut errors = Vec::new();
    for registry_name in registry_names.iter().rev() {
        if let Err(error) = font_key.delete_value(registry_name) {
            errors.push(format!("registry rollback failed: {error}"));
        }
    }
    if remove_copy && installed_path.exists() {
        if let Err(error) = fs::remove_file(installed_path) {
            errors.push(format!("managed copy cleanup failed: {error}"));
        }
    }
    errors
}

#[cfg(windows)]
fn rollback_error_suffix(errors: &[String]) -> String {
    if errors.is_empty() {
        String::new()
    } else {
        format!("; {}", errors.join("; "))
    }
}

#[cfg(windows)]
fn add_font_resource(path: &Path) -> Result<(), String> {
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::Graphics::Gdi::AddFontResourceExW;

    let wide_path = path
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let added = unsafe { AddFontResourceExW(wide_path.as_ptr(), 0, ptr::null()) };
    if added == 0 {
        return Err(format!(
            "Windows could not activate the font resource '{}'",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn remove_font_resource(path: &Path) -> Result<(), String> {
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::Graphics::Gdi::RemoveFontResourceExW;

    let wide_path = path
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let removed = unsafe { RemoveFontResourceExW(wide_path.as_ptr(), 0, ptr::null()) };
    if removed == 0 {
        return Err(format!(
            "Windows could not release the active font resource '{}'; close apps using it and retry",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn notify_windows_font_change() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_FONTCHANGE,
    };
    unsafe {
        let mut result = 0;
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_FONTCHANGE,
            0,
            0,
            SMTO_ABORTIFHUNG,
            5_000,
            &mut result,
        );
    }
}

#[cfg(not(windows))]
fn notify_windows_font_change() {}

#[tauri::command]
async fn notify_font_change() -> Result<(), AppError> {
    tauri::async_runtime::spawn_blocking(notify_windows_font_change)
        .await
        .map_err(|error| AppError::from(format!("Font change notification worker failed: {error}")))
}

#[tauri::command]
async fn deactivate_fonts(
    font_ids: Vec<String>,
    notify: Option<bool>,
    database: State<'_, AppDatabase>,
) -> Result<ActivationResult, AppError> {
    if font_ids.is_empty() {
        return Err(AppError::from(
            "Select at least one font to deactivate".to_owned(),
        ));
    }
    let database_path = database.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        deactivate_fonts_impl(database_path, font_ids, notify.unwrap_or(true))
    })
    .await
    .map_err(|error| AppError::from(format!("Font deactivation worker failed: {error}")))?
}

fn deactivate_fonts_impl(
    database_path: PathBuf,
    font_ids: Vec<String>,
    notify: bool,
) -> Result<ActivationResult, AppError> {
    let connection = connect(&database_path).map_err(AppError::from)?;
    let mut result = ActivationResult {
        activated: 0,
        deactivated: 0,
        failed: Vec::new(),
        skipped: Vec::new(),
    };
    for font_id in font_ids {
        match deactivate_font_impl(&connection, &font_id) {
            Ok(count) => result.deactivated += count,
            Err(error) => result.failed.push(SkippedFile {
                path: font_id,
                reason: error.message,
            }),
        }
    }
    if notify && result.deactivated > 0 {
        notify_windows_font_change();
    }
    Ok(result)
}

fn deactivate_font_impl(connection: &Connection, font_id: &str) -> Result<usize, AppError> {
    #[cfg(target_os = "macos")]
    {
        let activation: Option<String> = connection
            .query_row(
                "SELECT installed_path FROM font_activations WHERE font_id = ?1",
                [font_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| AppError::from(error.to_string()))?;
        let Some(installed_path_text) = activation else {
            return Ok(0);
        };
        let home = std::env::var_os("HOME")
            .ok_or_else(|| AppError::from("HOME directory is not available on macOS".to_owned()))?;
        let mac_fonts_dir = PathBuf::from(home).join("Library").join("Fonts");
        let installed_path = PathBuf::from(&installed_path_text);
        if installed_path.parent() != Some(mac_fonts_dir.as_path()) {
            return Err(AppError::from(
                "Refusing to remove a font outside ~/Library/Fonts".to_owned(),
            ));
        }
        if installed_path.is_file() {
            fs::remove_file(&installed_path).map_err(|error| {
                AppError::from(format!("Could not remove macOS font file: {error}"))
            })?;
        }
        connection
            .execute("DELETE FROM font_activations WHERE font_id = ?1", [font_id])
            .map_err(|error| AppError::from(error.to_string()))?;
        return Ok(1);
    }

    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = (connection, font_id);
        return Err(AppError::from(
            "Per-user font deactivation is supported on Windows and macOS".to_owned(),
        ));
    }

    #[cfg(windows)]
    {
        use winreg::{
            enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE},
            RegKey,
        };

        let collection: Option<(String, String)> = connection
            .query_row(
                "SELECT format, path FROM fonts WHERE id = ?1",
                [font_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| AppError::from(error.to_string()))?;
        if let Some((format, source_path)) = collection {
            if is_font_collection(&format) {
                return deactivate_font_collection_impl(connection, font_id, &source_path);
            }
        }

        let activation: Option<(String, String)> = connection
            .query_row(
                "SELECT registry_name, installed_path FROM font_activations WHERE font_id = ?1",
                [font_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| AppError::from(error.to_string()))?;
        let Some((registry_name, installed_path_text)) = activation else {
            return Ok(0);
        };
        let managed_fonts = PathBuf::from(
            std::env::var_os("LOCALAPPDATA")
                .ok_or_else(|| AppError::from("LOCALAPPDATA is not available".to_owned()))?,
        )
        .join("Microsoft")
        .join("Windows")
        .join("Fonts");
        let installed_path = PathBuf::from(&installed_path_text);
        if !installed_path.parent().is_some_and(|parent| {
            parent
                .to_string_lossy()
                .eq_ignore_ascii_case(&managed_fonts.to_string_lossy())
        }) {
            return Err(AppError::from(
                "Refusing to remove a font outside the managed per-user font folder".to_owned(),
            ));
        }

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let font_key = hkcu
            .open_subkey_with_flags(
                "Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts",
                KEY_READ | KEY_WRITE,
            )
            .map_err(|error| {
                AppError::from(format!(
                    "Could not open per-user font registry for deactivation: {error}"
                ))
            })?;
        let current_value = font_key
            .get_value::<String, _>(&registry_name)
            .map_err(|error| {
                AppError::from(format!("Could not verify font registration: {error}"))
            })?;
        if !current_value.eq_ignore_ascii_case(&installed_path_text) {
            return Err(AppError::from(
                "Windows font registration changed; left it untouched for safety".to_owned(),
            ));
        }
        remove_font_resource(&installed_path).map_err(AppError::from)?;
        if let Err(error) = font_key.delete_value(&registry_name) {
            add_font_resource(&installed_path).map_err(|rollback_error| {
                AppError::from(format!(
                    "Could not unregister font ({error}); activation rollback failed: {rollback_error}"
                ))
            })?;
            return Err(AppError::from(format!(
                "Could not unregister font: {error}"
            )));
        }
        if let Err(error) =
            connection.execute("DELETE FROM font_activations WHERE font_id = ?1", [font_id])
        {
            font_key
                .set_value(&registry_name, &installed_path_text)
                .map_err(|rollback_error| {
                    AppError::from(format!(
                        "Could not save font deactivation state ({error}); registry rollback failed: {rollback_error}"
                    ))
                })?;
            add_font_resource(&installed_path).map_err(|rollback_error| {
                AppError::from(format!(
                    "Could not save font deactivation state ({error}); activation rollback failed: {rollback_error}"
                ))
            })?;
            return Err(AppError::from(format!(
                "Could not save font deactivation state: {error}"
            )));
        }
        let remaining_uses: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM font_activations WHERE installed_path = ?1",
                [&installed_path_text],
                |row| row.get(0),
            )
            .map_err(|error| AppError::from(error.to_string()))?;
        if remaining_uses == 0 && installed_path.exists() {
            fs::remove_file(&installed_path).map_err(|error| {
                AppError::from(format!(
                    "Font was unregistered, but its managed copy could not be removed: {error}"
                ))
            })?;
        }
        Ok(1)
    }
}

#[cfg(windows)]
fn deactivate_font_collection_impl(
    connection: &Connection,
    requested_font_id: &str,
    source_path: &str,
) -> Result<usize, AppError> {
    use winreg::{
        enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE},
        RegKey,
    };

    let mut statement = connection
        .prepare(
            "SELECT f.id, a.registry_name, a.installed_path
             FROM fonts f LEFT JOIN font_activations a ON a.font_id = f.id
             WHERE f.path = ?1 AND f.format IN ('TTC', 'OTC')
             ORDER BY f.face_index",
        )
        .map_err(|error| AppError::from(error.to_string()))?;
    let faces = statement
        .query_map([source_path], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .map_err(|error| AppError::from(error.to_string()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| AppError::from(error.to_string()))?;
    drop(statement);
    if !faces.iter().any(|face| face.0 == requested_font_id) {
        return Err(AppError::from(
            "The font collection no longer has any indexed faces".to_owned(),
        ));
    }
    let activations = faces
        .iter()
        .filter_map(|(id, registry_name, installed_path)| {
            Some((id, registry_name.as_ref()?, installed_path.as_ref()?))
        })
        .collect::<Vec<_>>();
    if activations.is_empty() {
        return Ok(0);
    }
    if activations.len() != faces.len() {
        return Err(AppError::from(
            "This font collection has inconsistent activation state; left it untouched for safety"
                .to_owned(),
        ));
    }
    let installed_path_text = activations[0].2;
    if activations
        .iter()
        .any(|(_, _, path)| !path.eq_ignore_ascii_case(installed_path_text))
    {
        return Err(AppError::from(
            "This font collection has inconsistent installed paths; left it untouched for safety"
                .to_owned(),
        ));
    }
    let managed_fonts = PathBuf::from(
        std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| AppError::from("LOCALAPPDATA is not available".to_owned()))?,
    )
    .join("Microsoft")
    .join("Windows")
    .join("Fonts");
    let installed_path = PathBuf::from(installed_path_text);
    if !installed_path.parent().is_some_and(|parent| {
        parent
            .to_string_lossy()
            .eq_ignore_ascii_case(&managed_fonts.to_string_lossy())
    }) {
        return Err(AppError::from(
            "Refusing to remove a font collection outside the managed per-user font folder"
                .to_owned(),
        ));
    }

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let font_key = hkcu
        .open_subkey_with_flags(
            "Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts",
            KEY_READ | KEY_WRITE,
        )
        .map_err(|error| {
            AppError::from(format!(
                "Could not open per-user font registry for deactivation: {error}"
            ))
        })?;
    for (_, registry_name, _) in &activations {
        let current_value = font_key
            .get_value::<String, _>(registry_name)
            .map_err(|error| {
                AppError::from(format!("Could not verify font registration: {error}"))
            })?;
        if !current_value.eq_ignore_ascii_case(installed_path_text) {
            return Err(AppError::from(
                "Windows font registration changed; left the collection untouched for safety"
                    .to_owned(),
            ));
        }
    }

    remove_font_resource(&installed_path).map_err(AppError::from)?;
    let mut removed_names = Vec::new();
    for (_, registry_name, _) in &activations {
        if let Err(error) = font_key.delete_value(registry_name) {
            let mut rollback_errors = Vec::new();
            for removed_name in &removed_names {
                if let Err(rollback_error) = font_key.set_value(removed_name, installed_path_text) {
                    rollback_errors.push(format!("registry rollback failed: {rollback_error}"));
                }
            }
            if let Err(rollback_error) = add_font_resource(&installed_path) {
                rollback_errors.push(format!("font resource rollback failed: {rollback_error}"));
            }
            return Err(AppError::from(format!(
                "Could not unregister font collection: {error}{}",
                if rollback_errors.is_empty() {
                    String::new()
                } else {
                    format!("; {}", rollback_errors.join("; "))
                }
            )));
        }
        removed_names.push(registry_name);
    }

    if let Err(error) = connection.execute(
        "DELETE FROM font_activations
         WHERE font_id IN (
             SELECT id FROM fonts WHERE path = ?1 AND format IN ('TTC', 'OTC')
         )",
        [source_path],
    ) {
        let mut rollback_errors = Vec::new();
        for (_, registry_name, _) in &activations {
            if let Err(rollback_error) = font_key.set_value(registry_name, installed_path_text) {
                rollback_errors.push(format!("registry rollback failed: {rollback_error}"));
            }
        }
        if let Err(rollback_error) = add_font_resource(&installed_path) {
            rollback_errors.push(format!("font resource rollback failed: {rollback_error}"));
        }
        return Err(AppError::from(format!(
            "Could not save font collection deactivation state: {error}{}",
            if rollback_errors.is_empty() {
                String::new()
            } else {
                format!("; {}", rollback_errors.join("; "))
            }
        )));
    }
    if installed_path.exists() {
        fs::remove_file(&installed_path).map_err(|error| {
            AppError::from(format!(
                "Font collection was unregistered, but its managed copy could not be removed: {error}"
            ))
        })?;
    }
    Ok(activations.len())
}

fn scan_font_folder_impl(database_path: PathBuf, root_id: String) -> Result<ScanResult, AppError> {
    let mut seen = HashSet::new();
    let mut fonts = Vec::new();
    let mut skipped_files = Vec::new();
    let mut connection = connect(&database_path).map_err(AppError::from)?;
    let root_path: String = connection
        .query_row(
            "SELECT path FROM font_roots WHERE id = ?1",
            [&root_id],
            |row| row.get(0),
        )
        .map_err(|error| AppError::from(format!("Font folder was not found: {error}")))?;
    if !Path::new(&root_path).is_dir() {
        return Err(AppError::from(format!(
            "Font folder is unavailable: {root_path}"
        )));
    }
    let transaction = connection
        .transaction()
        .map_err(|error| AppError::from(error.to_string()))?;
    let mut scanned_directories = 0;
    let mut folders_to_scan = vec![PathBuf::from(&root_path)];
    let mut can_prune_missing_files = true;

    while let Some(folder) = folders_to_scan.pop() {
        let entries = fs::read_dir(&folder).map_err(|error| {
            AppError::from(format!(
                "Could not read font folder '{}': {error}",
                folder.display()
            ))
        })?;
        scanned_directories += 1;
        for result in entries {
            let entry = match result {
                Ok(entry) => entry,
                Err(error) => {
                    can_prune_missing_files = false;
                    skipped_files.push(SkippedFile {
                        path: folder.display().to_string(),
                        reason: format!("Could not read directory entry: {error}"),
                    });
                    continue;
                }
            };
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(error) => {
                    can_prune_missing_files = false;
                    skipped_files.push(SkippedFile {
                        path: entry.path().display().to_string(),
                        reason: format!("Could not inspect file: {error}"),
                    });
                    continue;
                }
            };
            if file_type.is_symlink() {
                continue;
            }
            let path = entry.path();
            if file_type.is_dir() {
                folders_to_scan.push(path);
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            if !is_supported_font(&path) {
                continue;
            }
            let path_text = path.to_string_lossy().into_owned();
            if !seen.insert(path_text.to_lowercase()) {
                continue;
            }

            match parse_font_faces(&path, &root_path) {
                Ok(records) => {
                    for record in records {
                        transaction
                            .execute(
                                "INSERT INTO fonts (
                                    id, family, style, format, path, face_index, root_id, source,
                                    version, weight, is_variable, supports_arabic,
                                    supports_latin, modified_at, scanned_at
                                 ) VALUES (
                                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                                    ?13, ?14, CURRENT_TIMESTAMP
                                 )
                                 ON CONFLICT(path, face_index) DO UPDATE SET
                                    id = excluded.id,
                                    root_id = excluded.root_id,
                                    family = excluded.family,
                                    style = excluded.style,
                                    format = excluded.format,
                                    source = excluded.source,
                                    version = excluded.version,
                                    weight = excluded.weight,
                                    is_variable = excluded.is_variable,
                                    supports_arabic = excluded.supports_arabic,
                                    supports_latin = excluded.supports_latin,
                                    modified_at = excluded.modified_at,
                                    scanned_at = CURRENT_TIMESTAMP",
                                params![
                                    record.id,
                                    record.family,
                                    record.style,
                                    record.format,
                                    record.path,
                                    record.face_index,
                                    root_id,
                                    record.source,
                                    record.version,
                                    record.weight,
                                    i64::from(record.is_variable),
                                    i64::from(record.supports_arabic),
                                    i64::from(record.supports_latin),
                                    record.modified_at
                                ],
                            )
                            .map_err(|error| AppError::from(error.to_string()))?;
                        fonts.push(record);
                    }
                }
                Err(reason) => skipped_files.push(SkippedFile {
                    path: path_text,
                    reason,
                }),
            }
        }
    }

    let indexed_paths = if can_prune_missing_files {
        let mut statement = transaction
            .prepare("SELECT id, path FROM fonts WHERE root_id = ?1")
            .map_err(|error| AppError::from(error.to_string()))?;
        let rows = statement
            .query_map([&root_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|error| AppError::from(error.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| AppError::from(error.to_string()))?;
        rows
    } else {
        Vec::new()
    };
    for (id, path) in indexed_paths {
        if !seen.contains(&path.to_lowercase()) {
            transaction
                .execute("DELETE FROM fonts WHERE id = ?1", [id])
                .map_err(|error| AppError::from(error.to_string()))?;
        }
    }

    transaction
        .commit()
        .map_err(|error| AppError::from(error.to_string()))?;

    fonts.sort_by(|left, right| {
        left.family
            .to_lowercase()
            .cmp(&right.family.to_lowercase())
            .then_with(|| left.style.to_lowercase().cmp(&right.style.to_lowercase()))
    });

    Ok(ScanResult {
        root_id,
        fonts,
        skipped_files,
        scanned_directories,
    })
}

fn is_supported_font(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("ttf" | "otf" | "ttc" | "otc")
    )
}

fn parse_font_faces(path: &Path, source: &str) -> Result<Vec<FontRecord>, String> {
    const MAX_FONT_SIZE: u64 = 128 * 1024 * 1024;
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    if metadata.len() > MAX_FONT_SIZE {
        return Err("Font file exceeds the 128 MiB scan limit".to_owned());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    fs::File::open(path)
        .map_err(|error| error.to_string())?
        .take(MAX_FONT_SIZE + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_FONT_SIZE {
        return Err("Font file grew beyond the 128 MiB scan limit".to_owned());
    }
    let format = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("unknown")
        .to_ascii_uppercase();
    let path_text = path.to_string_lossy().into_owned();
    let modified_at = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default();

    let face_count = ttf_parser::fonts_in_collection(&bytes).unwrap_or(1);
    let mut records = Vec::with_capacity(face_count as usize);
    for face_index in 0..face_count {
        let face = match ttf_parser::Face::parse(&bytes, face_index) {
            Ok(face) => face,
            Err(_) => continue,
        };
        let family = font_name(&face, ttf_parser::name_id::TYPOGRAPHIC_FAMILY)
            .or_else(|| font_name(&face, ttf_parser::name_id::FAMILY))
            .ok_or_else(|| format!("Font face {face_index} has no family name"))?;
        let style = font_name(&face, ttf_parser::name_id::TYPOGRAPHIC_SUBFAMILY)
            .or_else(|| font_name(&face, ttf_parser::name_id::SUBFAMILY))
            .unwrap_or_else(|| "Regular".to_owned());
        let version = font_name(&face, ttf_parser::name_id::VERSION);
        let (supports_arabic, supports_latin) = script_coverage(&face);
        records.push(FontRecord {
            id: format!("{}:{face_index}", path_text.to_lowercase()),
            face_index: i64::from(face_index),
            family,
            style,
            format: format.clone(),
            path: path_text.clone(),
            source: source.to_owned(),
            version,
            weight: i64::from(face.weight().to_number()),
            is_variable: face.is_variable(),
            supports_arabic,
            supports_latin,
            is_activated: false,
            modified_at,
        });
    }

    if records.is_empty() {
        return Err("No readable font faces found".to_owned());
    }
    Ok(records)
}

fn font_name(face: &ttf_parser::Face<'_>, name_id: u16) -> Option<String> {
    face.names()
        .into_iter()
        .filter(|name| name.name_id == name_id)
        .find_map(|name| name.to_string())
}

fn script_coverage(face: &ttf_parser::Face<'_>) -> (bool, bool) {
    let arabic = [
        (0x0621, 0x064A),
        (0x064B, 0x065F),
        (0x0660, 0x0669),
        (0x0671, 0x06D3),
        (0x06F0, 0x06F9),
        (0x0750, 0x077F),
        (0x0870, 0x089F),
        (0x08A0, 0x08FF),
        (0xFB50, 0xFDFF),
        (0xFE70, 0xFEFF),
    ];
    let latin = [
        (0x0020, 0x007E),
        (0x00A0, 0x00FF),
        (0x0100, 0x024F),
        (0x1E00, 0x1EFF),
        (0x2C60, 0x2C7F),
        (0xA720, 0xA7FF),
    ];

    let arabic_letters = "ءابتثجحخدذرزسشصضطظعغفقكلمنهويىئؤة";
    let latin_letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let arabic_letter_count = count_glyphs(face, arabic_letters);
    let latin_letter_count = count_glyphs(face, latin_letters);
    let arabic_glyph_count =
        if arabic_letter_count >= 18 && ranges_have_glyphs_at_least(face, &arabic, 20) {
            20
        } else {
            0
        };
    let latin_glyph_count =
        if latin_letter_count >= 44 && ranges_have_glyphs_at_least(face, &latin, 44) {
            44
        } else {
            0
        };
    classify_language_coverage(
        arabic_glyph_count,
        arabic_letter_count,
        latin_glyph_count,
        latin_letter_count,
    )
}

fn count_glyphs(face: &ttf_parser::Face<'_>, characters: &str) -> usize {
    characters
        .chars()
        .filter(|character| has_mapped_glyph(face, *character))
        .count()
}

fn has_mapped_glyph(face: &ttf_parser::Face<'_>, character: char) -> bool {
    face.glyph_index(character)
        .is_some_and(|glyph| glyph.0 != 0)
}

fn ranges_have_glyphs_at_least(
    face: &ttf_parser::Face<'_>,
    ranges: &[(u32, u32)],
    threshold: usize,
) -> bool {
    let mut count = 0;
    for (start, end) in ranges {
        for codepoint in *start..=*end {
            if char::from_u32(codepoint).is_some_and(|character| has_mapped_glyph(face, character))
            {
                count += 1;
                if count >= threshold {
                    return true;
                }
            }
        }
    }
    false
}

fn classify_language_coverage(
    arabic_glyph_count: usize,
    arabic_letter_count: usize,
    latin_glyph_count: usize,
    latin_letter_count: usize,
) -> (bool, bool) {
    (
        arabic_glyph_count >= 20 && arabic_letter_count >= 18,
        latin_glyph_count >= 44 && latin_letter_count >= 44,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_directory() -> PathBuf {
        static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "fontmaster-pro-tests-{}-{}",
            std::process::id(),
            NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn supported_font_extensions_are_case_insensitive() {
        assert!(is_supported_font(Path::new("regular.TTF")));
        assert!(is_supported_font(Path::new("collection.ttc")));
        assert!(!is_supported_font(Path::new("web.woff2")));
        assert!(!is_supported_font(Path::new("notes.txt")));
    }

    #[test]
    fn font_collections_are_recognized_case_insensitively() {
        assert!(is_font_collection("TTC"));
        assert!(is_font_collection("otc"));
        assert!(!is_font_collection("TTF"));
        assert!(!is_font_collection("OTF"));
    }

    #[test]
    fn google_fonts_catalog_keeps_open_source_families_and_builds_install_slugs() {
        let response = r#")]}' 
        {"familyMetadataList":[
          {"family":"ABeeZee","category":"Sans Serif","popularity":2,"isOpenSource":true,"subsets":["latin"]},
          {"family":"Closed Font","category":"Display","popularity":1,"isOpenSource":false,"subsets":["latin"]}
        ]}"#;

        let families = parse_google_fonts_catalog(response).unwrap();
        assert_eq!(families.len(), 1);
        assert_eq!(families[0].family, "ABeeZee");
        assert_eq!(families[0].slug, "abeezee");
        assert_eq!(google_font_slug("IBM Plex Sans"), "ibmplexsans");
    }

    #[test]
    #[ignore = "requires access to Google Fonts and GitHub"]
    fn google_font_install_downloads_fonts_and_their_license() {
        let directory = temp_directory();
        let database_path = directory.join("fontmaster.sqlite3");
        let fonts_root = directory.join("Google Fonts");
        fs::create_dir_all(&directory).unwrap();
        let families = list_google_fonts_impl().unwrap();

        assert!(families.iter().any(|family| family.slug == "abeezee"));
        let result = install_google_font_impl(
            database_path.clone(),
            fonts_root.clone(),
            "abeezee".to_owned(),
        )
        .unwrap();

        assert!(!result.fonts.is_empty());
        assert!(fonts_root.join("abeezee").join("OFL.txt").is_file());
        assert!(result
            .fonts
            .iter()
            .all(|font| font.source == result.root_id));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn font_registry_names_are_unique_per_managed_face() {
        let first =
            font_registration_name("Example Sans", "Regular", "TTF", "c:\\fonts\\one.ttf:0");
        let same_face =
            font_registration_name("Example Sans", "Regular", "TTF", "c:\\fonts\\one.ttf:0");
        let second =
            font_registration_name("Example Sans", "Regular", "TTF", "c:\\fonts\\two.ttf:0");

        assert_eq!(first, same_face);
        assert_ne!(first, second);
        assert!(first.contains("[FontMaster "));
        assert!(
            font_registration_name("Example Collection", "Regular", "OTC", "face:0")
                .contains("(OpenType)")
        );
    }

    #[test]
    fn app_behavior_settings_round_trip() {
        let directory = temp_directory();
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("app-behavior.json");
        let behavior = AppBehavior {
            hide_to_tray_on_close: true,
            start_on_system_start: true,
            start_hidden: true,
            skip_existing_system_fonts: true,
        };

        save_app_behavior(&path, &behavior).unwrap();

        assert!(load_app_behavior(&path).unwrap().start_hidden);
        assert_eq!(
            load_app_behavior(&path).unwrap().hide_to_tray_on_close,
            behavior.hide_to_tray_on_close
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn sparse_glyph_coverage_is_not_misclassified_as_script_support() {
        assert_eq!(classify_language_coverage(1, 1, 1, 1), (false, false));
        assert_eq!(classify_language_coverage(28, 22, 52, 48), (true, true));
        assert_eq!(classify_language_coverage(28, 22, 0, 0), (true, false));
    }

    #[test]
    fn existing_windows_font_registry_entries_match_family_and_style() {
        let installed = [
            registry_font_name_aliases("Cambria & Cambria Math (TrueType)"),
            registry_font_name_aliases(
                "Microsoft JhengHei & Microsoft JhengHei UI Bold (TrueType)",
            ),
            registry_font_name_aliases(
                "Akhy&Okhty Regular (TrueType) [FontMaster ddb6e8b50f5c6700]",
            ),
            registry_font_name_aliases("Aku & Kamu Regular (OpenType)"),
            registry_font_name_aliases("VIP Hala Bold VIP Hala Bold (TrueType)"),
            registry_font_name_aliases("Hazim-Regular ☞ (OpenType)"),
            registry_font_name_aliases("Arial (TrueType)"),
            registry_font_name_aliases("Arial Bold (OpenType)"),
            registry_font_name_aliases("Arial Nova (TrueType)"),
        ]
        .into_iter()
        .flatten()
        .collect::<HashSet<_>>();
        assert!(registry_contains_font_family(
            &installed,
            "Cambria Math",
            "Regular"
        ));
        assert!(registry_contains_font_family(
            &installed,
            "Microsoft JhengHei UI",
            "Bold"
        ));
        assert!(registry_contains_font_family(
            &installed,
            "Akhy&Okhty",
            "Regular"
        ));
        assert!(registry_contains_font_family(
            &installed,
            "Aku & Kamu",
            "Regular"
        ));
        assert!(registry_contains_font_family(
            &installed, "VIP Hala", "Bold"
        ));
        assert!(registry_contains_font_family(
            &installed,
            "Hazim-Regular",
            "Regular"
        ));
        assert!(registry_contains_font_family(
            &installed, "Arial", "Regular"
        ));
        assert!(registry_contains_font_family(&installed, "Arial", "Bold"));
        assert!(!registry_contains_font_family(
            &installed, "Arial", "Italic"
        ));
        assert!(!registry_contains_font_family(
            &installed, "Arial N", "Regular"
        ));
    }

    #[test]
    fn newly_activated_font_styles_are_visible_to_the_rest_of_a_bulk_operation() {
        let mut installed = HashSet::new();
        remember_font_family_style(&mut installed, "VIP Watan KSa", "Bold Y");

        assert!(registry_contains_font_family(
            &installed,
            "VIP Watan KSa",
            "Bold Y"
        ));
        assert!(!registry_contains_font_family(
            &installed,
            "VIP Watan KSa",
            "Regular"
        ));
    }

    #[test]
    fn collection_activation_state_is_shared_by_every_indexed_face() {
        let directory = temp_directory();
        let font_root = directory.join("fonts");
        fs::create_dir_all(&font_root).unwrap();
        let database_path = directory.join("library.sqlite3");
        let connection = connect(&database_path).unwrap();
        let root_path = font_root.to_string_lossy().into_owned();
        let collection_path = font_root.join("example.ttc").to_string_lossy().into_owned();
        connection
            .execute(
                "INSERT INTO font_roots (id, path) VALUES ('collection-root', ?1)",
                [&root_path],
            )
            .unwrap();
        for (id, family, face_index) in [
            ("collection-face-0", "Example Sans", 0),
            ("collection-face-1", "Example Serif", 1),
        ] {
            connection
                .execute(
                    "INSERT INTO fonts (
                        id, family, style, format, path, face_index, root_id, source,
                        weight, is_variable, supports_arabic, supports_latin, modified_at
                     ) VALUES (?1, ?2, 'Regular', 'TTC', ?3, ?4, 'collection-root', ?5,
                               400, 0, 0, 1, 0)",
                    params![id, family, collection_path, face_index, root_path],
                )
                .unwrap();
        }
        connection
            .execute(
                "INSERT INTO font_activations (
                    font_id, registry_name, installed_path, source_path
                 ) VALUES (
                    'collection-face-0', 'Example Sans [FontMaster test]',
                    'C:\\Users\\test\\Fonts\\fontmaster-example.ttc', ?1
                 )",
                [&collection_path],
            )
            .unwrap();
        drop(connection);

        let fonts = list_fonts_impl(database_path).unwrap();
        assert_eq!(fonts.len(), 2);
        assert!(fonts.iter().all(|font| font.is_activated));

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn existing_fontmaster_registration_is_recovered_only_for_its_managed_copy() {
        let directory = temp_directory();
        fs::create_dir_all(&directory).unwrap();
        let managed_copy = directory.join("fontmaster-existing.ttf");
        fs::write(&managed_copy, b"font fixture").unwrap();

        assert!(managed_registration_matches(
            &managed_copy.to_string_lossy(),
            &managed_copy
        ));
        assert!(!managed_registration_matches(
            "C:\\Windows\\Fonts\\arial.ttf",
            &managed_copy
        ));

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn library_shows_only_user_added_font_folders_and_never_removes_source_files() {
        let directory = temp_directory();
        let database_path = directory.join("library.sqlite3");
        let font_root = directory.join("managed-fonts");
        fs::create_dir_all(&font_root).unwrap();
        let connection = connect(&database_path).unwrap();
        connection
            .execute(
                "INSERT INTO fonts (
                    id, family, style, format, path, face_index, source, version,
                    weight, is_variable, supports_arabic, supports_latin, modified_at
                 ) VALUES ('legacy-system-font', 'System Font', 'Regular', 'TTF',
                           'C:\\\\Windows\\\\Fonts\\\\system.ttf', 0, 'Windows', NULL,
                           400, 0, 0, 1, 0)",
                [],
            )
            .unwrap();
        drop(connection);

        let windows_fonts = PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("Fonts");
        let font_source = fs::read_dir(windows_fonts)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| {
                is_supported_font(path)
                    && path.extension().is_some_and(|ext| {
                        matches!(
                            ext.to_str()
                                .unwrap_or_default()
                                .to_ascii_lowercase()
                                .as_str(),
                            "ttf" | "otf"
                        )
                    })
                    && parse_font_faces(path, "fixture").is_ok()
            })
            .expect("Windows test machine should have a readable TTF or OTF font");
        let font_path = font_root.join(font_source.file_name().unwrap());
        fs::copy(&font_source, &font_path).unwrap();

        let result = add_font_folder_impl(
            database_path.clone(),
            font_root.to_string_lossy().into_owned(),
        )
        .unwrap();
        assert_eq!(
            result.root_id,
            font_root.canonicalize().unwrap().to_string_lossy()
        );
        assert!(!result.fonts.is_empty());

        let visible_fonts = list_fonts_impl(database_path.clone()).unwrap();
        assert!(!visible_fonts
            .iter()
            .any(|font| font.id == "legacy-system-font"));
        assert!(visible_fonts
            .iter()
            .all(|font| font.source == result.root_id));
        let preview =
            get_font_preview_impl(database_path.clone(), visible_fonts[0].id.clone()).unwrap();
        assert!(!preview.data_base64.is_empty());

        remove_font_folder_impl(database_path, result.root_id).unwrap();
        assert!(
            font_path.is_file(),
            "Removing a folder must not delete its source font"
        );
        fs::remove_dir_all(directory).unwrap();
    }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let app_data = app.path().app_data_dir()?;
            fs::create_dir_all(&app_data)?;
            let database_path = app_data.join("fontmaster.sqlite3");
            connect(&database_path).map_err(std::io::Error::other)?;
            let google_fonts_root = app_data.join("Google Fonts");
            ensure_google_fonts_root(&database_path, &google_fonts_root)
                .map_err(std::io::Error::other)?;
            let fontshare_root = app_data.join("Fontshare");
            ensure_google_fonts_root(&database_path, &fontshare_root)
                .map_err(std::io::Error::other)?;
            app.manage(AppDatabase(database_path));
            app.manage(GoogleFontsRoot(google_fonts_root));
            app.manage(FontshareFontsRoot(fontshare_root));

            let settings_path = app_data.join("app-behavior.json");
            let behavior = load_app_behavior(&settings_path).map_err(std::io::Error::other)?;
            set_windows_startup(behavior.start_on_system_start, behavior.start_hidden)
                .map_err(std::io::Error::other)?;
            app.manage(AppBehaviorState {
                settings_path,
                behavior: Mutex::new(behavior.clone()),
            });

            let show_item =
                MenuItem::with_id(app, "show", "Show RUSUM FONTS", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &quit_item])?;
            let icon = app
                .default_window_icon()
                .cloned()
                .ok_or_else(|| std::io::Error::other("The RUSUM FONTS tray icon is missing"))?;
            TrayIconBuilder::with_id("fontmaster-tray")
                .icon(icon)
                .tooltip("RUSUM FONTS")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "show" => show_main_window(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if matches!(
                        event,
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                    ) {
                        show_main_window(tray.app_handle());
                    }
                })
                .build(app)?
                .set_visible(behavior.hide_to_tray_on_close || behavior.start_hidden)?;

            let window = app
                .get_webview_window("main")
                .ok_or_else(|| std::io::Error::other("Main FontMaster window was not created"))?;
            let app_handle = app.handle().clone();
            let close_window = window.clone();
            window.on_window_event(move |event| {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    let hide_to_tray = app_handle
                        .state::<AppBehaviorState>()
                        .behavior
                        .lock()
                        .map(|behavior| behavior.hide_to_tray_on_close)
                        .unwrap_or(false);
                    if hide_to_tray {
                        api.prevent_close();
                        if let Err(error) = close_window.hide() {
                            eprintln!("Could not hide FontMaster to the system tray: {error}");
                        }
                    }
                }
            });
            if std::env::args().any(|argument| argument == "--hidden") {
                window.hide()?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_app_behavior,
            set_app_behavior,
            list_adobe_apps,
            list_google_fonts,
            install_google_font,
            list_fontshare_fonts,
            install_fontshare_font,
            list_fonts,
            list_font_roots,
            add_font_folder,
            rescan_font_folder,
            remove_font_folder,
            get_font_preview,
            activate_fonts,
            deactivate_fonts,
            notify_font_change
        ])
        .build(tauri::generate_context!())
        .expect("error while building FontMaster Pro")
        .run(|_, _| {});
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        if let Err(error) = window.show() {
            eprintln!("Could not show the FontMaster window: {error}");
            return;
        }
        if let Err(error) = window.set_focus() {
            eprintln!("Could not focus the FontMaster window: {error}");
        }
    }
}
