export interface FontRecord {
  id: string;
  faceIndex: number;
  family: string;
  style: string;
  format: string;
  path: string;
  source: string;
  version: string | null;
  weight: number;
  isVariable: boolean;
  supportsArabic: boolean;
  supportsLatin: boolean;
  isActivated: boolean;
  modifiedAt: number;
}

export interface FontRoot {
  id: string;
  path: string;
  fontCount: number;
}

export interface ScanResult {
  rootId: string;
  fonts: FontRecord[];
  skippedFiles: { path: string; reason: string }[];
  scannedDirectories: number;
}

export interface ActivationResult {
  activated: number;
  deactivated: number;
  failed: { path: string; reason: string }[];
  skipped: { path: string; reason: string }[];
}

export interface FontPreview {
  format: string;
  dataBase64: string;
}

export interface GoogleFontFamily {
  family: string;
  slug: string;
  category: string;
  popularity: number;
  subsets: string[];
}

export interface FontshareFamily {
  family: string;
  slug: string;
  category: string;
  styleCount: number;
  designer: string;
}

export type LanguageFilter = "all" | "arabic" | "latin" | "both" | "other";
