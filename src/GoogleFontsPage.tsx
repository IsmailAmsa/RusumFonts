import { useDeferredValue, useMemo, useState } from "react";
import type { FontRecord, GoogleFontFamily } from "./types";

interface GoogleFontsPageProps {
  families: GoogleFontFamily[];
  loading: boolean;
  busySlug: string | null;
  libraryFontsBySlug: Map<string, FontRecord[]>;
  error: string;
  notice: string;
  onRefresh: () => void;
  onToggleActivation: (font: GoogleFontFamily, libraryFonts: FontRecord[]) => void;
}

const PAGE_SIZE = 60;
const GF_FILTERS = [
  { id: "all", label: "All" },
  { id: "arabic", label: "Arabic" },
  { id: "sans-serif", label: "Sans-Serif" },
  { id: "serif", label: "Serif" },
  { id: "display", label: "Display" },
  { id: "monospace", label: "Monospace" },
  { id: "handwriting", label: "Handwriting" },
] as const;

export function GoogleFontsPage({
  families,
  loading,
  busySlug,
  libraryFontsBySlug,
  error,
  notice,
  onRefresh,
  onToggleActivation,
}: GoogleFontsPageProps) {
  const [query, setQuery] = useState("");
  const [catFilter, setCatFilter] = useState<string>("all");
  const [visibleCount, setVisibleCount] = useState(PAGE_SIZE);
  const deferredQuery = useDeferredValue(query);

  const matchingFamilies = useMemo(() => {
    const search = deferredQuery.trim().toLocaleLowerCase();
    return families.filter((font) => {
      if (catFilter === "arabic") {
        if (!font.subsets.some((s) => s.toLowerCase().includes("arabic"))) return false;
      } else if (catFilter !== "all") {
        if (font.category.toLowerCase() !== catFilter) return false;
      }
      if (!search) return true;
      return [font.family, font.category, ...font.subsets].join(" ").toLocaleLowerCase().includes(search);
    });
  }, [families, deferredQuery, catFilter]);

  const visibleFamilies = matchingFamilies.slice(0, visibleCount);

  return (
    <div className="google-fonts-page">
      <header className="google-fonts-heading">
        <div>
          <div className="eyebrow">GOOGLE FONTS · OPEN SOURCE</div>
          <h1>Browse &amp; Activate Free Fonts</h1>
          <p>Download and activate any open-source Google Font family directly into Windows in one click.</p>
        </div>
        <div className="google-font-heading-actions">
          <span className="google-font-count">{matchingFamilies.length.toLocaleString()} families</span>
          <button className="settings-secondary" onClick={onRefresh} disabled={loading}>
            {loading ? "Loading…" : "Refresh catalog"}
          </button>
        </div>
      </header>

      <div className="gf-controls-row">
        <label className="google-font-search">
          <span aria-hidden="true">⌕</span>
          <input
            aria-label="Search Google Fonts"
            placeholder="Search families, styles, or scripts (e.g. Cairo, Inter, Arabic)…"
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setVisibleCount(PAGE_SIZE);
            }}
          />
          {query && (
            <button type="button" className="clear-search" onClick={() => setQuery("")} aria-label="Clear">×</button>
          )}
        </label>

        <div className="gf-pill-row" role="tablist" aria-label="Filter Google Fonts">
          {GF_FILTERS.map((f) => (
            <button
              key={f.id}
              type="button"
              className={`gf-pill ${catFilter === f.id ? "selected" : ""}`}
              onClick={() => {
                setCatFilter(f.id);
                setVisibleCount(PAGE_SIZE);
              }}
            >
              {f.label}
            </button>
          ))}
        </div>
      </div>

      {error && <div className="google-font-notice google-font-error" role="alert">{error}</div>}
      {notice && <div className="google-font-notice" role="status">{notice}</div>}
      {loading ? (
        <div className="google-font-empty">Loading Google Fonts catalog…</div>
      ) : matchingFamilies.length === 0 ? (
        <div className="google-font-empty">
          {families.length === 0
            ? "The catalog is empty. Check your internet connection and try again."
            : `No Google Fonts match “${query}”.`}
        </div>
      ) : (
        <>
          <div className="google-font-results" aria-label="Google Fonts catalog">
            {visibleFamilies.map((font) => {
              const libraryFonts = libraryFontsBySlug.get(font.slug) ?? [];
              const activeCount = libraryFonts.filter((face) => face.isActivated).length;
              const isBusy = busySlug === font.slug;
              const isActive = libraryFonts.length > 0 && activeCount === libraryFonts.length;
              const isPartiallyActive = activeCount > 0 && !isActive;
              const hasArabic = font.subsets.some((s) => s.toLowerCase().includes("arabic"));
              return (
                <article className={`google-font-card ${isActive ? "is-active" : ""}`} key={font.slug}>
                  <div className="google-font-card-heading">
                    <div className="google-font-family">{font.family}</div>
                    <span>{font.category}</span>
                  </div>
                  <div className="google-font-sample" aria-hidden="true">
                    {hasArabic ? "أبجد · Aa Bb" : "Aa Bb Gg 0123"}
                  </div>
                  <div className="google-font-card-footer">
                    <span>{font.subsets.filter((subset) => subset !== "menu").slice(0, 3).join(", ") || "Multiple scripts"}</span>
                    <button
                      className={isActive ? "settings-secondary" : "settings-primary"}
                      disabled={isBusy || busySlug !== null}
                      onClick={() => onToggleActivation(font, libraryFonts)}
                    >
                      {isBusy
                        ? "Working…"
                        : isActive
                          ? "Deactivate"
                          : isPartiallyActive
                            ? `Activate (${activeCount}/${libraryFonts.length})`
                            : "Activate"}
                    </button>
                  </div>
                </article>
              );
            })}
          </div>
          {visibleCount < matchingFamilies.length && (
            <button className="settings-secondary google-font-more" onClick={() => setVisibleCount((count) => count + PAGE_SIZE)}>
              Show more ({(matchingFamilies.length - visibleCount).toLocaleString()} remaining)
            </button>
          )}
        </>
      )}

      <p className="google-font-attribution">
        Font files and their open-source licenses are saved locally the first time a family is activated. Deactivating a family removes it from Windows while keeping files locally for instant reactivation.
      </p>
    </div>
  );
}
