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
                "
