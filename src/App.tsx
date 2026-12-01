import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import rusumLogo from "./assets/rusum-logo.png";
import { SettingsPage } from "./SettingsPage";
import { GoogleFontsPage } from "./GoogleFontsPage";
import { FontsharePage } from "./FontsharePage";
import { loadSettings, persistSettings } from "./settings";
import type { AdobeApp, AppBehavior, UserSettings } from "./settings";
import type {
  ActivationResult,
  FontPreview,
  FontRecord,
  FontRoot,
  LanguageFilter,
  ScanResult,
  GoogleFontFamily,
  FontshareFamily,
} from "./types";

const ALL_ROOTS = "all";
const languageItems: { id: LanguageFilter; label: string }[] = [
  { id: "all", label: "All scripts" },
  { id: "arabic", label: "Arabic" },
  { id: "latin", label: "Latin" },
  { id: "both", label: "Arabic + Latin" },
  { id: "other", label: "Other" },
];

type SortMode = "name-asc" | "name-desc" | "active-first" | "styles-desc" | "newest";

const SORT_ITEMS: { id: SortMode; label: string }[] = [
  { id: "name-asc", label: "Sort: A → Z" },
  { id: "name-desc", label: "Sort: Z → A" },
  { id: "active-first", label: "Sort: Active first" },
  { id: "styles-desc", label: "Sort: Most styles" },
  { id: "newest", label: "Sort: Newest" },
];

const englishSample = "RUSUM STUDIO — Design Beyond Borders. 0123456789";

/* ============================================================================
   HIGH-SPEED LRU FONTFACE CACHE (Eliminates disk re-reads & flicker on scroll)
   ============================================================================ */
const MAX_CACHED_FACES = 90;
const fontFaceCache = new Map<string, { face: FontFace; family: string }>();
const inFlightLoads = new Map<string, Promise<string>>();

function touchCache(id: string): string | null {
  const entry = fontFaceCache.get(id);
  if (!entry) return null;
  fontFaceCache.delete(id);
  fontFaceCache.set(id, entry);
  return entry.family;
}

function loadFontFaceCached(font: FontRecord): Promise<string> {
  const existing = touchCache(font.id);
  if (existing) return Promise.resolve(existing);

  const pending = inFlightLoads.get(font.id);
  if (pending) return pending;

  const familyName = `RusumFontPreview-${font.id}`;
  const promise = (async () => {
    const preview = await invoke<FontPreview>("get_font_preview", { fontId: font.id });
    const mime = preview.format === "otf" ? "font/otf" : "font/ttf";
    const loadedFace = await new FontFace(
      familyName,
      `url(data:${mime};base64,${preview.dataBase64})`,
      { weight: String(font.weight) },
    ).load();

    document.fonts.add(loadedFace);
    fontFaceCache.set(font.id, { face: loadedFace, family: familyName });

    if (fontFaceCache.size > MAX_CACHED_FACES) {
      const oldestKey = fontFaceCache.keys().next().value;
      if (oldestKey) {
        const oldest = fontFaceCache.get(oldestKey);
        if (oldest) document.fonts.delete(oldest.face);
        fontFaceCache.delete(oldestKey);
      }
    }
    return familyName;
  })().finally(() => {
    inFlightLoads.delete(font.id);
  });

  inFlightLoads.set(font.id, promise);
  return promise;
}

function languageLabel(font: FontRecord): string {
  if (font.supportsArabic && font.supportsLatin) return "Arabic + Latin";
  if (font.supportsArabic) return "Arabic";
  if (font.supportsLatin) return "Latin";
  return "Other";
}

function matchesLibraryFilters(
  font: FontRecord,
  rootId: string,
  collectionFontSet: Set<string> | null,
  language: LanguageFilter,
  normalizedQuery: string,
): boolean {
  if (collectionFontSet && !collectionFontSet.has(font.id)) return false;
  if (rootId !== ALL_ROOTS && font.source !== rootId) return false;

  if (language !== "all") {
    if (language === "arabic" && !(font.supportsArabic && !font.supportsLatin)) return false;
    if (language === "latin" && !(font.supportsLatin && !font.supportsArabic)) return false;
    if (language === "both" && !(font.supportsArabic && font.supportsLatin)) return false;
    if (language === "other" && (font.supportsArabic || font.supportsLatin)) return false;
  }

  if (!normalizedQuery) return true;
  return (
    font.family.toLocaleLowerCase().includes(normalizedQuery) ||
    font.style.toLocaleLowerCase().includes(normalizedQuery) ||
    font.format.toLocaleLowerCase().includes(normalizedQuery)
  );
}

function errorMessage(reason: unknown): string {
  if (typeof reason === "string") return reason;
  if (
    reason !== null &&
    typeof reason === "object" &&
    "message" in reason &&
    typeof reason.message === "string"
  ) {
    return reason.message;
  }
  return String(reason);
}

function FontSpecimen({ font, text, size }: { font: FontRecord; text: string; size: number }) {
  const specimenRef = useRef<HTMLDivElement>(null);
  const [loadedFamily, setLoadedFamily] = useState<string>(() => touchCache(font.id) ?? "");
  const [previewError, setPreviewError] = useState("");

  useEffect(() => {
    const format = font.format.toUpperCase();
    if (format !== "TTF" && format !== "OTF") {
      setPreviewError("Live preview is unavailable for font collections.");
      return;
    }

    const cached = touchCache(font.id);
    if (cached) {
      setLoadedFamily(cached);
      return;
    }

    const element = specimenRef.current;
    if (!element) return;
    const scrollRoot = element.closest(".library-scroll");
    let cancelled = false;

    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) {
            observer.disconnect();
            loadFontFaceCached(font)
              .then((fam) => {
                if (!cancelled) setLoadedFamily(fam);
              })
              .catch((reason) => {
                if (!cancelled) setPreviewError(errorMessage(reason));
              });
            break;
          }
        }
      },
      { root: scrollRoot, rootMargin: "220px 0px" },
    );
    observer.observe(element);

    return () => {
      cancelled = true;
      observer.disconnect();
    };
  }, [font]);

  return (
    <div
      ref={specimenRef}
      className={`card-specimen ${loadedFamily ? "specimen-ready" : "specimen-loading"}`}
      dir="auto"
      title={previewError || font.path}
      style={{
        fontSize: `${size}px`,
        fontWeight: Math.max(100, Math.min(900, font.weight)),
        fontFamily: loadedFamily ? `"${loadedFamily}", sans-serif` : "inherit",
      }}
    >
      {text}
    </div>
  );
}

function App() {
  const [settings, setSettings] = useState<UserSettings>(loadSettings);
  const [adobeApps, setAdobeApps] = useState<AdobeApp[]>([]);
  const [adobeAppsLoading, setAdobeAppsLoading] = useState(false);
  const [fonts, setFonts] = useState<FontRecord[]>([]);
  const [roots, setRoots] = useState<FontRoot[]>([]);
  const [selectedRootId, setSelectedRootId] = useState(ALL_ROOTS);
  const [selectedCollectionId, setSelectedCollectionId] = useState<string | null>(null);
  const [filter, setFilter] = useState<LanguageFilter>("all");
  const [sortMode, setSortMode] = useState<SortMode>("name-asc");
  const [activationFilter, setActivationFilter] = useState<"all" | "active" | "inactive" | "favorites">("all");
  const [viewMode, setViewMode] = useState<"list" | "grid">("list");
  const [showSettings, setShowSettings] = useState(false);
  const [showGoogleFonts, setShowGoogleFonts] = useState(false);
  const [googleFonts, setGoogleFonts] = useState<GoogleFontFamily[]>([]);
  const [googleFontsLoading, setGoogleFontsLoading] = useState(false);
  const [busyGoogleSlug, setBusyGoogleSlug] = useState<string | null>(null);
  const [googleFontsError, setGoogleFontsError] = useState("");
  const [googleFontsNotice, setGoogleFontsNotice] = useState("");
  const [showFontshare, setShowFontshare] = useState(false);
  const [fontshareFonts, setFontshareFonts] = useState<FontshareFamily[]>([]);
  const [fontshareLoading, setFontshareLoading] = useState(false);
  const [busyFontshareSlug, setBusyFontshareSlug] = useState<string | null>(null);
  const [fontshareError, setFontshareError] = useState("");
  const [fontshareNotice, setFontshareNotice] = useState("");
  const [query, setQuery] = useState("");
  const deferredQuery = useDeferredValue(query);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [checkedIds, setCheckedIds] = useState<Set<string>>(new Set());
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [previewText, setPreviewText] = useState(
    () => settings.samples.find((sample) => sample.id === settings.defaultSampleId)?.text ?? englishSample,
  );
  const [previewSize, setPreviewSize] = useState(settings.defaultFontSize);
  const [scanning, setScanning] = useState(false);
  const [busyAction, setBusyAction] = useState(false);
  const [activationProgress, setActivationProgress] = useState<{
    action: "activate" | "deactivate";
    processed: number;
    total: number;
    changed: number;
  } | null>(null);
  const libraryScrollRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const scrollRafRef = useRef<number | null>(null);
  const [libraryScrollTop, setLibraryScrollTop] = useState(0);
  const [libraryViewportHeight, setLibraryViewportHeight] = useState(640);
  const [notice, setNotice] = useState("");
  const [skippedFiles, setSkippedFiles] = useState<ScanResult["skippedFiles"]>([]);
  const [error, setError] = useState("");

  async function refreshLibrary() {
    const [nextFonts, nextRoots] = await Promise.all([
      invoke<FontRecord[]>("list_fonts"),
      invoke<FontRoot[]>("list_font_roots"),
    ]);
    setFonts(nextFonts);
    setRoots(nextRoots);
    const idSet = new Set(nextFonts.map((f) => f.id));
    setCheckedIds((previous) => new Set([...previous].filter((id) => idSet.has(id))));
  }

  useEffect(() => {
    refreshLibrary().catch((reason: unknown) => setError(errorMessage(reason)));
    invoke<AppBehavior>("get_app_behavior")
      .then((appBehavior) => setSettings((previous) => ({ ...previous, appBehavior })))
      .catch((reason: unknown) => setError(errorMessage(reason)));
    void refreshAdobeApps();
  }, []);

  useEffect(() => {
    persistSettings(settings);
  }, [settings]);

  useEffect(() => {
    const root = document.documentElement;
    const systemTheme = window.matchMedia("(prefers-color-scheme: dark)");
    const updateTheme = () => {
      root.dataset.theme = settings.theme === "system"
        ? (systemTheme.matches ? "dark" : "light")
        : settings.theme;
    };
    updateTheme();
    systemTheme.addEventListener("change", updateTheme);
    return () => systemTheme.removeEventListener("change", updateTheme);
  }, [settings.theme]);

  // Fast keyboard shortcuts: Ctrl+K focuses search, Esc clears search or leaves settings
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setShowSettings(false);
        setShowGoogleFonts(false);
        setShowFontshare(false);
        setTimeout(() => searchInputRef.current?.focus(), 20);
      } else if (e.key === "Escape") {
        if (showSettings) setShowSettings(false);
        else if (query) setQuery("");
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [query, showSettings]);

  useEffect(() => {
    const element = libraryScrollRef.current;
    if (!element || settings.scrollSpeed === "normal") return;
    const multiplier = settings.scrollSpeed === "fast" ? 1.8 : 0.55;
    const adjustWheel = (event: WheelEvent) => {
      event.preventDefault();
      element.scrollTop += event.deltaY * multiplier;
    };
    element.addEventListener("wheel", adjustWheel, { passive: false });
    return () => element.removeEventListener("wheel", adjustWheel);
  }, [settings.scrollSpeed]);

  function updateSettings(changes: Partial<UserSettings>) {
    setSettings((previous) => ({ ...previous, ...changes }));
    if (changes.defaultFontSize !== undefined) setPreviewSize(changes.defaultFontSize);
    if (changes.defaultSampleId !== undefined || changes.samples !== undefined) {
      const sampleId = changes.defaultSampleId ?? settings.defaultSampleId;
      const samples = changes.samples ?? settings.samples;
      const sample = samples.find((item) => item.id === sampleId);
      if (sample) setPreviewText(sample.text);
    }
  }

  const favoriteSet = useMemo(() => new Set(settings.favoriteFontIds), [settings.favoriteFontIds]);

  const activeCollection = useMemo(
    () => settings.collections.find((c) => c.id === selectedCollectionId) ?? null,
    [settings.collections, selectedCollectionId],
  );
  const activeCollectionSet = useMemo(
    () => (activeCollection ? new Set(activeCollection.fontIds) : null),
    [activeCollection],
  );

  const normalizedQuery = useMemo(() => deferredQuery.trim().toLocaleLowerCase(), [deferredQuery]);

  const matchingFonts = useMemo(
    () => fonts.filter((font) => matchesLibraryFilters(font, selectedRootId, activeCollectionSet, filter, normalizedQuery)),
    [activeCollectionSet, filter, fonts, normalizedQuery, selectedRootId],
  );

  const activationCounts = useMemo(() => {
    let active = 0;
    let favorites = 0;
    for (const f of matchingFonts) {
      if (f.isActivated) active++;
      if (favoriteSet.has(f.id)) favorites++;
    }
    return {
      all: matchingFonts.length,
      active,
      inactive: matchingFonts.length - active,
      favorites,
    };
  }, [matchingFonts, favoriteSet]);

  const visibleFonts = useMemo(
    () => matchingFonts.filter((font) => (
      activationFilter === "all" ||
      (activationFilter === "active" && font.isActivated) ||
      (activationFilter === "inactive" && !font.isActivated) ||
      (activationFilter === "favorites" && favoriteSet.has(font.id))
    )),
    [activationFilter, matchingFonts, favoriteSet],
  );

  const visibleFontGroups = useMemo(() => {
    const groups = new Map<string, { family: string; fonts: FontRecord[]; activeCount: number; newest: number }>();
    for (const font of visibleFonts) {
      const key = settings.groupFamilies ? `${font.source}\0${font.family}` : font.id;
      const existing = groups.get(key);
      if (existing) {
        existing.fonts.push(font);
        if (font.isActivated) existing.activeCount++;
        if (font.modifiedAt > existing.newest) existing.newest = font.modifiedAt;
      } else {
        groups.set(key, {
          family: font.family,
          fonts: [font],
          activeCount: font.isActivated ? 1 : 0,
          newest: font.modifiedAt,
        });
      }
    }
    const list = [...groups.entries()].map(([key, group]) => ({ key, ...group }));
    list.sort((a, b) => {
      if (sortMode === "name-desc") return b.family.localeCompare(a.family);
      if (sortMode === "active-first") {
        const diff = (b.activeCount > 0 ? 1 : 0) - (a.activeCount > 0 ? 1 : 0);
        return diff !== 0 ? diff : a.family.localeCompare(b.family);
      }
      if (sortMode === "styles-desc") {
        const diff = b.fonts.length - a.fonts.length;
        return diff !== 0 ? diff : a.family.localeCompare(b.family);
      }
      if (sortMode === "newest") return b.newest - a.newest;
      return a.family.localeCompare(b.family);
    });
    return list;
  }, [settings.groupFamilies, visibleFonts, sortMode]);

  const familySizes = useMemo(() => {
    const counts = new Map<string, number>();
    for (const font of fonts) {
      const key = `${font.source}\0${font.family}`;
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
    return counts;
  }, [fonts]);

  const rowHeight = viewMode === "list"
    ? Math.max(138, Math.ceil(previewSize * 2.9 + 68))
    : Math.max(176, Math.ceil(previewSize * 2.9 + 92));
  const firstVisibleIndex = Math.max(0, Math.floor(libraryScrollTop / rowHeight) - 3);
  const lastVisibleIndex = Math.min(
    visibleFontGroups.length,
    Math.ceil((libraryScrollTop + libraryViewportHeight) / rowHeight) + 4,
  );
  const renderedFontGroups = visibleFontGroups.slice(firstVisibleIndex, lastVisibleIndex);

  useEffect(() => {
    const element = libraryScrollRef.current;
    if (!element) return;
    const resizeObserver = new ResizeObserver(() => setLibraryViewportHeight(element.clientHeight));
    resizeObserver.observe(element);
    setLibraryViewportHeight(element.clientHeight);
    return () => resizeObserver.disconnect();
  }, []);

  useEffect(() => {
    if (libraryScrollRef.current) libraryScrollRef.current.scrollTop = 0;
    setLibraryScrollTop(0);
    setCheckedIds(new Set());
  }, [activationFilter, filter, normalizedQuery, selectedRootId, selectedCollectionId, viewMode, sortMode]);

  const handleLibraryScroll = useCallback((event: React.UIEvent<HTMLDivElement>) => {
    const top = event.currentTarget.scrollTop;
    if (scrollRafRef.current !== null) return;
    scrollRafRef.current = requestAnimationFrame(() => {
      scrollRafRef.current = null;
      setLibraryScrollTop(top);
    });
  }, []);

  const selectedFont = useMemo(
    () => fonts.find((font) => font.id === selectedId) ?? null,
    [fonts, selectedId],
  );

  const googleFontsBySlug = useMemo(() => {
    const map = new Map<string, FontRecord[]>();
    const googleFontsRoot = roots.find((root) => root.path.split(/[\\/]/).filter(Boolean).pop()?.toLowerCase() === "google fonts");
    if (!googleFontsRoot) return map;
    for (const font of fonts) {
      if (font.source !== googleFontsRoot.id) continue;
      const slug = font.path.slice(googleFontsRoot.path.length).split(/[\\/]/).filter(Boolean)[0]?.toLowerCase();
      if (slug) {
        const arr = map.get(slug);
        if (arr) arr.push(font);
        else map.set(slug, [font]);
      }
    }
    return map;
  }, [fonts, roots]);

  const fontshareFontsBySlug = useMemo(() => {
    const map = new Map<string, FontRecord[]>();
    const fsRoot = roots.find((root) => root.path.split(/[\\/]/).filter(Boolean).pop()?.toLowerCase() === "fontshare");
    if (!fsRoot) return map;
    for (const font of fonts) {
      if (font.source !== fsRoot.id) continue;
      const slug = font.path.slice(fsRoot.path.length).split(/[\\/]/).filter(Boolean)[0]?.toLowerCase();
      if (slug) {
        const arr = map.get(slug);
        if (arr) arr.push(font);
        else map.set(slug, [font]);
      }
    }
    return map;
  }, [fonts, roots]);

  function showLibrary() {
    setShowSettings(false);
    setShowGoogleFonts(false);
    setShowFontshare(false);
  }

  function copyFontName(family: string, id: string) {
    navigator.clipboard?.writeText(family).then(() => {
      setCopiedId(id);
      setTimeout(() => setCopiedId((cur) => (cur === id ? null : cur)), 1400);
    }).catch(() => {});
  }

  const checkedFonts = useMemo(
    () => visibleFonts.filter((font) => checkedIds.has(font.id)),
    [visibleFonts, checkedIds],
  );
  const visibleAreAllChecked = visibleFonts.length > 0 && visibleFonts.every((font) => checkedIds.has(font.id));

  async function addFontFolder() {
    setError("");
    try {
      const selection = await open({ directory: true, multiple: false, title: "Choose a font folder" });
      if (!selection || Array.isArray(selection)) return;
      setScanning(true);
      const result = await invoke<ScanResult>("add_font_folder", { path: selection });
      await refreshLibrary();
      setSelectedCollectionId(null);
      setSelectedRootId(result.rootId);
      setFilter("all");
      setSkippedFiles(result.skippedFiles);
      setNotice(`Scanned ${result.scannedDirectories} folders and indexed ${result.fonts.length} font faces.`);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setScanning(false);
    }
  }

  async function rescanFolder(root: FontRoot) {
    setError("");
    setNotice("");
    setSkippedFiles([]);
    setScanning(true);
    try {
      const result = await invoke<ScanResult>("rescan_font_folder", { rootId: root.id });
      await refreshLibrary();
      setNotice(`Scanned ${result.scannedDirectories} folders and indexed ${result.fonts.length} font faces.`);
      setSkippedFiles(result.skippedFiles);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setScanning(false);
    }
  }

  async function removeFolder(root: FontRoot) {
    if (!window.confirm(`Remove "${root.path}" from this library? Original font files will not be deleted.`)) {
      return;
    }
    setError("");
    try {
      await invoke("remove_font_folder", { rootId: root.id });
      await refreshLibrary();
      if (selectedRootId === root.id) setSelectedRootId(ALL_ROOTS);
      setNotice("Folder removed from the library. Source files were left untouched.");
    } catch (reason) {
      setError(errorMessage(reason));
    }
  }

  async function addAdobeFolder() {
    try {
      const selection = await open({ directory: true, multiple: false, title: "Choose an Adobe application folder" });
      if (!selection || Array.isArray(selection) || settings.adobePaths.includes(selection)) return;
      updateSettings({ adobePaths: [...settings.adobePaths, selection] });
    } catch (reason) {
      setError(errorMessage(reason));
    }
  }

  async function refreshAdobeApps() {
    setAdobeAppsLoading(true);
    try {
      setAdobeApps(await invoke<AdobeApp[]>("list_adobe_apps"));
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setAdobeAppsLoading(false);
    }
  }

  async function loadGoogleFonts() {
    setGoogleFontsLoading(true);
    setGoogleFontsError("");
    try {
      setGoogleFonts(await invoke<GoogleFontFamily[]>("list_google_fonts"));
    } catch (reason) {
      setGoogleFontsError(errorMessage(reason));
    } finally {
      setGoogleFontsLoading(false);
    }
  }

  function openGoogleFonts() {
    setShowSettings(false);
    setShowFontshare(false);
    setShowGoogleFonts(true);
    setGoogleFontsNotice("");
    if (googleFonts.length === 0) void loadGoogleFonts();
  }

  async function loadFontshareFonts() {
    setFontshareLoading(true);
    setFontshareError("");
    try {
      setFontshareFonts(await invoke<FontshareFamily[]>("list_fontshare_fonts"));
    } catch (reason) {
      setFontshareError(errorMessage(reason));
    } finally {
      setFontshareLoading(false);
    }
  }

  function openFontshare() {
    setShowSettings(false);
    setShowGoogleFonts(false);
    setShowFontshare(true);
    setFontshareNotice("");
    if (fontshareFonts.length === 0) void loadFontshareFonts();
  }

  async function toggleFontshareActivation(font: FontshareFamily, libraryFonts: FontRecord[]) {
    setBusyFontshareSlug(font.slug);
    setFontshareError("");
    setFontshareNotice("");
    try {
      let familyFonts = libraryFonts;
      if (familyFonts.length === 0) {
        setFontshareNotice(`Downloading ${font.family}…`);
        const result = await invoke<ScanResult>("install_fontshare_font", { slug: font.slug });
        const prefix = `${font.slug}\\`;
        const prefixUnix = `${font.slug}/`;
        familyFonts = result.fonts.filter((f) => {
          const norm = f.path.toLowerCase();
          return norm.includes(`\\${prefix}`) || norm.includes(`/${prefixUnix}`);
        });
        if (familyFonts.length === 0) familyFonts = result.fonts;
      }
      const activeCount = familyFonts.filter((face) => face.isActivated).length;
      const action = familyFonts.length > 0 && activeCount === familyFonts.length ? "deactivate" : "activate";
      const succeeded = await changeActivation(action, familyFonts);
      if (!succeeded) return;
      setFontshareNotice(`${font.family} ${action === "activate" ? "activated" : "deactivated"} in Windows.`);
    } catch (reason) {
      setFontshareError(errorMessage(reason));
    } finally {
      setBusyFontshareSlug(null);
    }
  }

  async function toggleGoogleFontActivation(font: GoogleFontFamily, libraryFonts: FontRecord[]) {
    setBusyGoogleSlug(font.slug);
    setGoogleFontsError("");
    setGoogleFontsNotice("");
    try {
      let familyFonts = libraryFonts;
      if (familyFonts.length === 0) {
        setGoogleFontsNotice(`Downloading ${font.family}…`);
        const result = await invoke<ScanResult>("install_google_font", { slug: font.slug });
        familyFonts = result.fonts;
      }
      const activeCount = familyFonts.filter((face) => face.isActivated).length;
      const action = familyFonts.length > 0 && activeCount === familyFonts.length ? "deactivate" : "activate";
      const succeeded = await changeActivation(action, familyFonts);
      if (!succeeded) return;
      setGoogleFontsNotice(`${font.family} ${action === "activate" ? "activated" : "deactivated"} in Windows.`);
    } catch (reason) {
      setGoogleFontsError(errorMessage(reason));
    } finally {
      setBusyGoogleSlug(null);
    }
  }

  async function changeAppBehavior(appBehavior: AppBehavior) {
    setError("");
    try {
      const saved = await invoke<AppBehavior>("set_app_behavior", { behavior: appBehavior });
      setSettings((previous) => ({ ...previous, appBehavior: saved }));
    } catch (reason) {
      setError(errorMessage(reason));
    }
  }

  function toggleFontGroup(fontsInGroup: FontRecord[]) {
    setCheckedIds((previous) => {
      const next = new Set(previous);
      const allChecked = fontsInGroup.every((font) => next.has(font.id));
      for (const font of fontsInGroup) {
        if (allChecked) next.delete(font.id);
        else next.add(font.id);
      }
      return next;
    });
  }

  function toggleFavorite(fontId: string) {
    setSettings((previous) => ({
      ...previous,
      favoriteFontIds: previous.favoriteFontIds.includes(fontId)
        ? previous.favoriteFontIds.filter((id) => id !== fontId)
        : [...previous.favoriteFontIds, fontId],
    }));
  }

  function toggleVisibleFonts() {
    setCheckedIds((previous) => {
      const next = new Set(previous);
      if (visibleAreAllChecked) visibleFonts.forEach((font) => next.delete(font.id));
      else visibleFonts.forEach((font) => next.add(font.id));
      return next;
    });
  }

  async function changeActivation(action: "activate" | "deactivate", fontsToChange: FontRecord[]): Promise<boolean> {
    const ids = [...new Set(fontsToChange.filter((font) => (
      action === "activate" ? !font.isActivated : font.isActivated
    )).map((font) => font.id))];
    if (ids.length === 0) {
      setNotice(action === "activate" ? "All selected fonts are already active." : "None of the selected fonts are active.");
      return true;
    }

    setBusyAction(true);
    setError("");
    setNotice("");
    setSkippedFiles([]);
    setActivationProgress({ action, processed: 0, total: ids.length, changed: 0 });
    try {
      const failures: ActivationResult["failed"] = [];
      const skipped: ActivationResult["skipped"] = [];
      let changed = 0;
      const batchSize = 50;
      for (let offset = 0; offset < ids.length; offset += batchSize) {
        const batch = ids.slice(offset, offset + batchSize);
        const result = await invoke<ActivationResult>(
          action === "activate" ? "activate_fonts" : "deactivate_fonts",
          {
            fontIds: batch,
            notify: false,
            skipExistingSystemFonts: action === "activate" && settings.appBehavior.skipAlreadyInstalledFonts,
          },
        );
        changed += action === "activate" ? result.activated : result.deactivated;
        failures.push(...result.failed);
        skipped.push(...result.skipped);
        const processed = offset + batch.length;
        if (processed % 250 === 0 || processed === ids.length) {
          const failedIds = new Set(failures.map((failure) => failure.path));
          const skippedIds = new Set(skipped.map((item) => item.path));
          const processedIds = new Set(ids.slice(0, processed).filter((id) => (
            !failedIds.has(id) && !(action === "activate" && skippedIds.has(id))
          )));
          setFonts((previous) => previous.map((font) => (
            processedIds.has(font.id) ? { ...font, isActivated: action === "activate" } : font
          )));
          setSkippedFiles([...failures, ...skipped]);
        }
        setActivationProgress({ action, processed, total: ids.length, changed });
      }
      if (changed > 0) await invoke("notify_font_change");
      await refreshLibrary();
      setNotice(
        `${changed.toLocaleString()} font${changed === 1 ? "" : "s"} ${action === "activate" ? "activated" : "deactivated"}${action === "activate" && skipped.length > 0 ? ` · ${skipped.length.toLocaleString()} already-installed skipped` : ""}.`,
      );
      setError(failures.length > 0 ? `${failures.length.toLocaleString()} font${failures.length === 1 ? "" : "s"} could not be ${action === "activate" ? "activated" : "deactivated"}.` : "");
      setSkippedFiles([...failures, ...skipped]);
      if (failures.length > 0 && showGoogleFonts) {
        setGoogleFontsError(`${failures.length.toLocaleString()} font${failures.length === 1 ? "" : "s"} failed.`);
        return false;
      }
      return failures.length === 0;
    } catch (reason) {
      setError(errorMessage(reason));
      if (showGoogleFonts) setGoogleFontsError(errorMessage(reason));
      return false;
    } finally {
      setActivationProgress(null);
      setBusyAction(false);
    }
  }

  const pageTitle = activeCollection
    ? activeCollection.name
    : selectedRootId === ALL_ROOTS
      ? "All Font Folders"
      : (roots.find((root) => root.id === selectedRootId)?.path.split(/[\\/]/).filter(Boolean).pop() ?? "Library");

  return (
    <main className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <img src={rusumLogo} alt="Rusum Studio" className="brand-logo" />
          <div className="brand-chips">
            <span className="brand-chip-lime">FONTS</span>
            <span className="brand-chip-free">FREE</span>
          </div>
        </div>

        <div className="side-label">LIBRARY</div>
        <nav className="library-nav" aria-label="Font activation filter">
          <button className={`nav-item ${activationFilter === "all" && !showGoogleFonts && !showFontshare && !showSettings && !selectedCollectionId ? "selected" : ""}`} onClick={() => { showLibrary(); setSelectedCollectionId(null); setActivationFilter("all"); }}>
            <span className="nav-symbol">▦</span><span>All fonts</span><span className="nav-count">{activationCounts.all}</span>
          </button>
          <button className={`nav-item ${activationFilter === "active" && !showGoogleFonts && !showFontshare && !showSettings ? "selected" : ""}`} onClick={() => { showLibrary(); setActivationFilter("active"); }}>
            <span className="nav-dot is-active" /><span>Active</span><span className="nav-count">{activationCounts.active}</span>
          </button>
          <button className={`nav-item ${activationFilter === "inactive" && !showGoogleFonts && !showFontshare && !showSettings ? "selected" : ""}`} onClick={() => { showLibrary(); setActivationFilter("inactive"); }}>
            <span className="nav-dot" /><span>Inactive</span><span className="nav-count">{activationCounts.inactive}</span>
          </button>
          <button className={`nav-item ${activationFilter === "favorites" && !showGoogleFonts && !showFontshare && !showSettings ? "selected" : ""}`} onClick={() => { showLibrary(); setActivationFilter("favorites"); }}>
            <span className="favorite-nav-star" aria-hidden="true">★</span><span>Favorites</span><span className="nav-count">{activationCounts.favorites}</span>
          </button>
          <button className={`nav-item ${showGoogleFonts ? "selected" : ""}`} onClick={openGoogleFonts}>
            <span className="google-font-icon" aria-hidden="true">G</span><span>Google Fonts</span>
          </button>
          <button className={`nav-item ${showFontshare ? "selected" : ""}`} onClick={openFontshare}>
            <span className="google-font-icon" aria-hidden="true">F</span><span>Fontshare</span>
          </button>
        </nav>

        {settings.collections.length > 0 && (
          <>
            <div className="folder-heading">
              <div className="side-label">COLLECTIONS</div>
            </div>
            <nav className="folder-nav" aria-label="Font collections">
              {settings.collections.map((col) => (
                <button
                  key={col.id}
                  className={`nav-item ${selectedCollectionId === col.id && !showGoogleFonts && !showSettings ? "selected" : ""}`}
                  onClick={() => {
                    showLibrary();
                    setSelectedRootId(ALL_ROOTS);
                    setSelectedCollectionId(selectedCollectionId === col.id ? null : col.id);
                  }}
                >
                  <span className="nav-symbol">◈</span>
                  <span className="root-name">{col.name}</span>
                  <span className="nav-count">{col.fontIds.length}</span>
                </button>
              ))}
            </nav>
          </>
        )}

        <div className="folder-heading">
          <div className="side-label">FOLDERS</div>
          <button className="folder-add" onClick={addFontFolder} disabled={scanning} aria-label="Add font folder" title="Add font folder">+</button>
        </div>
        <nav className="folder-nav" aria-label="Added font folders">
          <button
            className={`nav-item ${selectedRootId === ALL_ROOTS && !selectedCollectionId && !showGoogleFonts && !showSettings ? "selected" : ""}`}
            onClick={() => { showLibrary(); setSelectedCollectionId(null); setSelectedRootId(ALL_ROOTS); }}
          >
            <span className="folder-icon">▱</span><span>All added folders</span>
            <span className="nav-count">{fonts.length}</span>
          </button>
          {roots.map((root) => (
            <div className={`root-item ${selectedRootId === root.id && !selectedCollectionId ? "selected" : ""}`} key={root.id}>
              <button className="root-select" onClick={() => { showLibrary(); setSelectedCollectionId(null); setSelectedRootId(root.id); }} title={root.path}>
                <span className="folder-icon">▱</span>
                <span className="root-name">{root.path.split(/[\\/]/).filter(Boolean).pop() || root.path}</span>
                <span className="nav-count">{root.fontCount}</span>
              </button>
              <button className="root-remove" onClick={() => removeFolder(root)} aria-label={`Remove ${root.path}`} title="Remove folder">×</button>
            </div>
          ))}
          {roots.length === 0 && <p className="folder-hint">Add a local folder to preview and activate fonts instantly.</p>}
        </nav>

        <div className="sidebar-foot">
          <button className="sidebar-primary-btn" onClick={addFontFolder} disabled={scanning}>
            <span>＋</span>{scanning ? "Scanning…" : "Add Font Folder"}
          </button>
          <button className={`sidebar-add ${showSettings ? "sidebar-add-selected" : ""}`} onClick={() => {
            setShowSettings((value) => !value);
            setShowGoogleFonts(false);
            setShowFontshare(false);
          }}>
            <span aria-hidden="true">⚙</span>{showSettings ? "Back to Library" : "Settings"}
          </button>
          <div className="copyright-notice">© 2026–2027 RUSUM STUDIO</div>
        </div>
      </aside>

      <section className="workspace">
        <header className="topbar">
          {showSettings ? (
            <div className="settings-topbar-title">RUSUM FONTS · SETTINGS</div>
          ) : showGoogleFonts ? (
            <div className="settings-topbar-title">GOOGLE FONTS · FREE CATALOG</div>
          ) : showFontshare ? (
            <div className="settings-topbar-title">FONTSHARE · FREE COMMERCIAL BRANDING FONTS</div>
          ) : (
            <>
              <div className="view-controls" role="group" aria-label="Font layout">
                <button className={viewMode === "list" ? "selected" : ""} onClick={() => setViewMode("list")} aria-label="List view" title="List view">☷</button>
                <button className={viewMode === "grid" ? "selected" : ""} onClick={() => setViewMode("grid")} aria-label="Grid view" title="Grid view">▦</button>
              </div>
              <div className="size-toolbar">
                <span className="size-glyph" aria-hidden="true">Aa</span>
                <input aria-label="Preview font size" type="range" min="14" max="96" value={previewSize} onChange={(event) => {
                  const size = Number(event.target.value);
                  setPreviewSize(size);
                  setSettings((previous) => ({ ...previous, defaultFontSize: size }));
                }} />
                <strong>{previewSize}px</strong>
                <button onClick={() => updateSettings({ defaultFontSize: 40 })} aria-label="Reset preview size" title="Reset size">↺</button>
              </div>
              <div className="topbar-actions">
                <label className="language-select">
                  <span className="sr-only">Sort fonts</span>
                  <select value={sortMode} onChange={(event) => setSortMode(event.target.value as SortMode)}>
                    {SORT_ITEMS.map((item) => <option value={item.id} key={item.id}>{item.label}</option>)}
                  </select>
                </label>
                <label className="language-select">
                  <span className="sr-only">Filter by language</span>
                  <select value={filter} onChange={(event) => setFilter(event.target.value as LanguageFilter)}>
                    {languageItems.map((item) => <option value={item.id} key={item.id}>{item.label}</option>)}
                  </select>
                </label>
                <div className="searchbox">
                  <span aria-hidden="true">⌕</span>
                  <input
                    ref={searchInputRef}
                    aria-label="Search fonts"
                    placeholder="Search fonts (Ctrl+K)"
                    value={query}
                    onChange={(event) => setQuery(event.target.value)}
                  />
                  {query && (
                    <button className="clear-search" onClick={() => setQuery("")} aria-label="Clear search" title="Clear search">×</button>
                  )}
                </div>
              </div>
            </>
          )}
        </header>

        <div className="content">
          {showSettings ? (
            <>
              {error && <div className="settings-error" role="alert">{error}</div>}
              <SettingsPage
                settings={settings}
                onChange={updateSettings}
                roots={roots}
                onAddFontFolder={() => void addFontFolder()}
                onRemoveFontFolder={(root) => void removeFolder(root)}
                onAddAdobeFolder={() => void addAdobeFolder()}
                selectedFontIds={[...checkedIds]}
                adobeApps={adobeApps}
                adobeAppsLoading={adobeAppsLoading}
                onRefreshAdobeApps={() => void refreshAdobeApps()}
                onBehaviorChange={(behavior) => void changeAppBehavior(behavior)}
              />
            </>
          ) : showGoogleFonts ? (
            <GoogleFontsPage
              families={googleFonts}
              loading={googleFontsLoading}
              busySlug={busyGoogleSlug}
              libraryFontsBySlug={googleFontsBySlug}
              error={googleFontsError}
              notice={googleFontsNotice}
              onRefresh={() => void loadGoogleFonts()}
              onToggleActivation={(font, libraryFonts) => void toggleGoogleFontActivation(font, libraryFonts)}
            />
          ) : showFontshare ? (
            <FontsharePage
              families={fontshareFonts}
              loading={fontshareLoading}
              busySlug={busyFontshareSlug}
              libraryFontsBySlug={fontshareFontsBySlug}
              error={fontshareError}
              notice={fontshareNotice}
              onRefresh={() => void loadFontshareFonts()}
              onToggleActivation={(font, libraryFonts) => void toggleFontshareActivation(font, libraryFonts)}
            />
          ) : (
            <>
              <div className="page-heading">
                <div>
                  <h1>{pageTitle}</h1>
                  <p>
                    {settings.groupFamilies ? `${visibleFontGroups.length.toLocaleString()} families · ` : ""}
                    {visibleFonts.length.toLocaleString()} faces · {activationCounts.active.toLocaleString()} active in Windows
                  </p>
                </div>
              </div>

              {(error || notice) && (
                <div className={error ? "notice error-notice" : "notice"} role={error ? "alert" : "status"}>
                  <div>
                    <span>{error || notice}</span>
                    {activationProgress && (
                      <progress
                        className="activation-progress"
                        max={activationProgress.total}
                        value={activationProgress.processed}
                      />
                    )}
                    {skippedFiles.length > 0 && (
                      <details className="scan-errors">
                        <summary>Show details ({skippedFiles.length})</summary>
                        <ul>
                          {skippedFiles.map((file) => {
                            const failedFont = fonts.find((font) => font.id === file.path);
                            return <li key={`${file.path}:${file.reason}`}><code>{failedFont?.family ?? file.path}</code>: {file.reason}</li>;
                          })}
                        </ul>
                      </details>
                    )}
                  </div>
                  <button onClick={() => { setError(""); setNotice(""); setSkippedFiles([]); }} aria-label="Dismiss message">×</button>
                </div>
              )}

              <div className="toolbar">
                <label className="select-all">
                  <input type="checkbox" checked={visibleAreAllChecked} onChange={toggleVisibleFonts} disabled={visibleFonts.length === 0} />
                  <span>Select all</span>
                </label>
                <div className="selection-actions">
                  <span>{checkedFonts.length ? `${checkedFonts.length} selected` : "Batch actions"}</span>
                  <button className="btn-lime-sm" onClick={() => void changeActivation("activate", checkedFonts)} disabled={busyAction || checkedIds.size === 0}>Activate selected</button>
                  <button className="quiet-action" onClick={() => void changeActivation("deactivate", checkedFonts)} disabled={busyAction || checkedIds.size === 0}>Deactivate</button>
                  <button className="quiet-action" onClick={() => void changeActivation("activate", visibleFonts)} disabled={busyAction || visibleFonts.length === 0}>
                    {activationFilter === "favorites" ? "Activate favorites" : "Activate all"}
                  </button>
                  {selectedRootId !== ALL_ROOTS && (
                    <button className="quiet-action" onClick={() => {
                      const root = roots.find((item) => item.id === selectedRootId);
                      if (root) void rescanFolder(root);
                    }} disabled={scanning}>{scanning ? "Scanning…" : "Rescan"}</button>
                  )}
                </div>
              </div>

              <div
                className="library-scroll"
                ref={libraryScrollRef}
                onScroll={handleLibraryScroll}
              >
                <div className={`font-grid ${viewMode}`}>
                  <div className="virtual-spacer" aria-hidden="true" style={{ height: firstVisibleIndex * rowHeight }} />
                  {renderedFontGroups.map((group) => {
                    const font = group.fonts.find((item) => item.id === selectedId) ?? group.fonts[0];
                    const activeCount = group.activeCount;
                    const allActive = activeCount === group.fonts.length;
                    const allChecked = group.fonts.every((item) => checkedIds.has(item.id));
                    const someChecked = group.fonts.some((item) => checkedIds.has(item.id));
                    const familySize = familySizes.get(`${font.source}\0${font.family}`) ?? group.fonts.length;
                    const isCollection = ["TTC", "OTC"].includes(font.format.toUpperCase());
                    const isFav = favoriteSet.has(font.id);
                    const styleLabel = settings.groupFamilies && familySize === 1
                      ? `${font.format} · ${font.weight}`
                      : `${font.style} · ${font.format} · ${font.weight}`;

                    return (
                      <article
                        className={`font-card ${group.fonts.some((item) => item.id === selectedId) ? "active-card" : ""}`}
                        key={group.key}
                        style={{ height: rowHeight }}
                      >
                        <div className="card-meta">
                          <label className="font-check" aria-label={`Select ${group.family}`}>
                            <input type="checkbox" checked={allChecked} ref={(input) => {
                              if (input) input.indeterminate = someChecked && !allChecked;
                            }} onChange={() => toggleFontGroup(group.fonts)} />
                          </label>
                          <span className={`activation-dot ${allActive ? "is-active" : ""} ${activeCount > 0 && !allActive ? "is-partial" : ""}`} />
                          <button
                            className={`favorite-toggle ${isFav ? "is-favorite" : ""}`}
                            onClick={(event) => { event.stopPropagation(); toggleFavorite(font.id); }}
                            aria-label={isFav ? "Remove from favorites" : "Add to favorites"}
                          >
                            {isFav ? "★" : "☆"}
                          </button>
                        </div>

                        <div className="font-card-content">
                          <div className="font-card-heading">
                            <span className="font-name">{group.family}</span>
                            {group.fonts.length > 1 ? (
                              <select
                                className="font-variant-select"
                                aria-label={`Choose ${group.family} style`}
                                value={font.id}
                                onClick={(event) => event.stopPropagation()}
                                onChange={(event) => setSelectedId(event.target.value)}
                              >
                                {group.fonts.map((variant) => (
                                  <option key={variant.id} value={variant.id}>
                                    {variant.style} · {variant.weight}{variant.isActivated ? " · Active" : ""}
                                  </option>
                                ))}
                              </select>
                            ) : <span className="font-style">{styleLabel}</span>}

                            <div className="card-quick-actions">
                              <button
                                type="button"
                                className="quick-copy-btn"
                                onClick={(e) => { e.stopPropagation(); copyFontName(group.family, group.key); }}
                                title="Copy font family name"
                              >
                                {copiedId === group.key ? "Copied ✓" : "Copy"}
                              </button>
                              <button
                                type="button"
                                className={`quick-toggle-btn ${allActive ? "is-on" : ""}`}
                                disabled={busyAction}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  void changeActivation(allActive ? "deactivate" : "activate", group.fonts);
                                }}
                                title={allActive ? "Deactivate family in Windows" : "Activate family in Windows"}
                              >
                                {allActive ? "ACTIVE" : "Activate"}
                              </button>
                            </div>
                          </div>

                          {isCollection && <span className="collection-note">{font.format} collection · all faces activate together</span>}

                          <button className="font-card-body" onClick={() => setSelectedId(font.id)} title={font.path}>
                            <FontSpecimen font={font} text={previewText || englishSample} size={previewSize} />
                            <div className="card-footer">
                              <span>{font.source.split(/[\\/]/).filter(Boolean).pop()}</span>
                              <span>{languageLabel(font)}</span>
                              {font.isVariable && <span className="var-chip">VARIABLE</span>}
                              {group.fonts.length > 1 && <span>{activeCount}/{group.fonts.length} active</span>}
                            </div>
                          </button>
                        </div>
                      </article>
                    );
                  })}
                  {visibleFonts.length === 0 && (
                    <div className="empty-state">
                      <div className="empty-icon">Aa</div>
                      <h2>{roots.length === 0 ? "Add your first font folder" : "No fonts match this view"}</h2>
                      <p>{roots.length === 0 ? "Choose a folder containing TTF or OTF fonts. Original files stay untouched on disk." : query ? `No fonts match “${query}”.` : "Try switching script filter or rescanning this folder."}</p>
                      {query && <button className="scan-button" onClick={() => setQuery("")}>Clear search</button>}
                      {roots.length === 0
                        ? <button className="scan-button" onClick={addFontFolder} disabled={scanning}>Choose Font Folder</button>
                        : selectedRootId !== ALL_ROOTS && <button className="scan-button" onClick={() => { const root = roots.find((item) => item.id === selectedRootId); if (root) void rescanFolder(root); }} disabled={scanning}>Rescan Folder</button>}
                    </div>
                  )}
                  {visibleFontGroups.length > 0 && (
                    <div
                      className="virtual-spacer"
                      aria-hidden="true"
                      style={{ height: (visibleFontGroups.length - lastVisibleIndex) * rowHeight }}
                    />
                  )}
                </div>
              </div>

              <footer className="preview-dock">
                <div className="preview-dock-heading">
                  <div>
                    <strong>{selectedFont ? `${selectedFont.family} · ${selectedFont.style}` : "Live Specimen Preview"}</strong>
                    <span title={selectedFont?.path}>
                      {selectedFont
                        ? `${selectedFont.format} · ${languageLabel(selectedFont)} · ${selectedFont.isVariable ? "Variable" : "Static"} · ${selectedFont.path}`
                        : "Type Arabic or Latin text below to preview all fonts simultaneously"}
                    </span>
                  </div>
                  {selectedFont && (
                    <div style={{ display: "flex", gap: 6, flex: "0 0 auto" }}>
                      <button
                        type="button"
                        className="quiet-action"
                        onClick={() => copyFontName(selectedFont.family, "dock")}
                      >
                        {copiedId === "dock" ? "Copied ✓" : "Copy Name"}
                      </button>
                      <button
                        className={`activation-button ${selectedFont.isActivated ? "deactivate-button" : ""}`}
                        onClick={() => void changeActivation(selectedFont.isActivated ? "deactivate" : "activate", [selectedFont])}
                        disabled={busyAction}
                      >
                        {selectedFont.isActivated ? "Deactivate" : "Activate"}
                      </button>
                    </div>
                  )}
                </div>
                <div className="preview-input-wrap">
                  <input id="preview-text" className="preview-input" dir="auto" value={previewText} onChange={(event) => setPreviewText(event.target.value)} placeholder="Type custom Arabic or Latin preview text…" />
                  <button onClick={() => setPreviewText(settings.samples.find((sample) => sample.id === settings.defaultSampleId)?.text ?? englishSample)} aria-label="Reset sample" title="Reset sample">↺</button>
                  {settings.samples.map((sample) => (
                    <button
                      className={previewText === sample.text ? "sample-selected" : ""}
                      key={sample.id}
                      onClick={() => setPreviewText(sample.text)}
                      title={sample.text}
                    >
                      {sample.text.slice(0, 3) || "Aa"}
                    </button>
                  ))}
                </div>
              </footer>
            </>
          )}
        </div>
      </section>
    </main>
  );
}

export default App;
