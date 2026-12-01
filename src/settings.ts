export interface PreviewSample {
  id: string;
  text: string;
}

export interface FontCollection {
  id: string;
  name: string;
  fontIds: string[];
}

export interface FontTag {
  id: string;
  name: string;
  fontIds: string[];
}

export interface AppBehavior {
  hideToTrayOnClose: boolean;
  startOnSystemStart: boolean;
  startHidden: boolean;
  skipAlreadyInstalledFonts: boolean;
}

export interface AdobeApp {
  id: string;
  name: string;
  version: string | null;
  location: string | null;
}

export interface UserSettings {
  defaultFontSize: number;
  scrollSpeed: "slow" | "normal" | "fast";
  groupFamilies: boolean;
  theme: "system" | "light" | "dark" | "black";
  defaultSampleId: string;
  samples: PreviewSample[];
  collections: FontCollection[];
  tags: FontTag[];
  adobePaths: string[];
  favoriteFontIds: string[];
  appBehavior: AppBehavior;
}

export const DEFAULT_SETTINGS: UserSettings = {
  defaultFontSize: 40,
  scrollSpeed: "normal",
  groupFamilies: true,
  theme: "dark",
  defaultSampleId: "rusum-bilingual",
  samples: [
    { id: "rusum-bilingual", text: "RUSUM STUDIO — Design Beyond Borders. 0123456789" },
    { id: "arabic-sample", text: "رسوم ستوديو — تصميم هويات بصرية وخطوط عربية احترافية." },
    { id: "english-pangram", text: "The quick brown fox jumps over the lazy dog." },
    { id: "display-caps", text: "ABCDEFGHIJKLM NOPQRSTUVWXYZ · 0123456789" },
  ],
  collections: [],
  tags: [],
  adobePaths: [],
  favoriteFontIds: [],
  appBehavior: {
    hideToTrayOnClose: false,
    startOnSystemStart: false,
    startHidden: false,
    skipAlreadyInstalledFonts: true,
  },
};

const STORAGE_KEY = "fontmaster.settings.v1";

export function loadSettings(): UserSettings {
  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    if (!stored) return DEFAULT_SETTINGS;
    const parsed: Partial<UserSettings> = JSON.parse(stored);
    const samples = Array.isArray(parsed.samples)
      ? parsed.samples.filter((sample): sample is PreviewSample => (
        typeof sample?.id === "string" && typeof sample.text === "string"
      ))
      : DEFAULT_SETTINGS.samples;
    const defaultSampleId = samples.some((sample) => sample.id === parsed.defaultSampleId)
      ? parsed.defaultSampleId!
      : samples[0]?.id ?? DEFAULT_SETTINGS.defaultSampleId;

    return {
      ...DEFAULT_SETTINGS,
      ...parsed,
      defaultFontSize: typeof parsed.defaultFontSize === "number"
        ? Math.min(96, Math.max(14, parsed.defaultFontSize))
        : DEFAULT_SETTINGS.defaultFontSize,
      scrollSpeed: parsed.scrollSpeed === "slow" || parsed.scrollSpeed === "fast"
        ? parsed.scrollSpeed
        : "normal",
      groupFamilies: typeof parsed.groupFamilies === "boolean" ? parsed.groupFamilies : true,
      theme: parsed.theme === "light" || parsed.theme === "dark" || parsed.theme === "black" ? parsed.theme : "system",
      defaultSampleId,
      samples,
      collections: Array.isArray(parsed.collections) ? parsed.collections : [],
      tags: Array.isArray(parsed.tags) ? parsed.tags : [],
      adobePaths: Array.isArray(parsed.adobePaths) ? parsed.adobePaths.filter((path) => typeof path === "string") : [],
      favoriteFontIds: Array.isArray(parsed.favoriteFontIds)
        ? [...new Set(parsed.favoriteFontIds.filter((id) => typeof id === "string"))]
        : [],
      appBehavior: {
        hideToTrayOnClose: parsed.appBehavior?.hideToTrayOnClose === true,
        startOnSystemStart: parsed.appBehavior?.startOnSystemStart === true,
        startHidden: parsed.appBehavior?.startHidden === true,
        skipAlreadyInstalledFonts: parsed.appBehavior?.skipAlreadyInstalledFonts !== false,
      },
    };
  } catch (reason) {
    console.error("Could not read saved FontMaster settings", reason);
    return DEFAULT_SETTINGS;
  }
}

export function persistSettings(settings: UserSettings) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(settings));
  } catch (reason) {
    console.error("Could not save FontMaster settings", reason);
  }
}
