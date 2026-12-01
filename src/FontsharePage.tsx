import { useDeferredValue, useEffect, useMemo, useState } from "react";
import type { FontRecord, FontshareFamily } from "./types";

interface FontsharePageProps {
  families: FontshareFamily[];
  loading: boolean;
  busySlug: string | null;
  libraryFontsBySlug: Map<string, FontRecord[]>;
  error: string;
  notice: string;
  onRefresh: () => void;
  onToggleActivation: (font: FontshareFamily, libraryFonts: FontRecord[]) => void;
}

const PAGE_SIZE = 48;
const FS_FILTERS = [
  { id: "all", label: "All" },
  { id: "sans", label: "Sans" },
  { id: "serif", label: "Serif" },
  { id: "display", label: "Display" },
  { id: "slab", label: "Slab" },
  { id: "handwritten", label: "Script" },
  { id: "mono", label: "Mono" },
] as const;

export function FontsharePage({
  families,
  loading,
  busySlug,
  libraryFontsBySlug,
  error,
  notice,
  onRefresh,
  onToggleActivation,
}: FontsharePageProps) {
  const [query, setQuery] = useState("");
  const [catFilter, setCatFilter] = useState<string>("all");
  const [visibleCount, setVisibleCount] = useState(PAGE_SIZE);
  const deferredQuery = useDeferredValue(query);

  const matchingFamilies = useMemo(() => {
    const search = deferredQuery.trim().toLocaleLowerCase();
    return families.filter((font) => {
      if (catFilter !== "all") {
        const cat = font.category.toLowerCase();
        if (!cat.includes(catFilter)) return false;
      }
      if (!search) return true;
      return [font.family, font.category, font.designer, font.slug]
        .join(" ")
        .toLocaleLowerCase()
        .includes(search);
    });
  }, [families, deferredQuery, catFilter]);

  const visibleFamilies = matchingFamilies.slice(0, visibleCount);

  // Load live Fontshare CSS specimens for visible cards in lightweight batches
  useEffect(() => {
    const slugs = visibleFamilies.slice(0, 36).map((f) => f.slug);
    if (slugs.length === 0) return;
    const linkId = "rusum-fontshare-preview-css";
    const params = slugs.map((s) => `f[]=${encodeURIComponent(s)}@400,700`).join("&");
    const href = `https://api.fontshare.com/v2/css?${params}&display=swap`;
    let link = document.getElementById(linkId) as HTMLLinkElement | null;
    if (!link) {
      link = document.createElement("link");
      link.id = linkId;
      link.rel = "stylesheet";
      document.head.appendChild(link);
    }
    if (link.href !== href) {
      link.href = href;
    }
  }, [visibleFamilies]);

  return (
    <div className="google-fonts-page">
      <header className="google-fonts-heading">
        <div>
          <div className="eyebrow">FONTSHARE · INDIAN TYPE FOUNDRY (100% FREE COMMERCIAL)</div>
          <h1>Studio Branding &amp; Display Fonts</h1>
          <p>Browse iconic free commercial typefaces (Satoshi, Clash Display, General Sans, Cabinet Grotesk &amp; more) and activate directly into Windows in one click.</p>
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
            aria-label="Search Fontshare"
            placeholder="Search Fontshare (e.g. Satoshi, Clash Display, General Sans, Switzer)…"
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

        <div className="gf-pill-row" role="tablist" aria-label="Filter Fontshare Fonts">
          {FS_FILTERS.map((f) => (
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
        <div className="google-font-empty">Loading Fontshare catalog…</div>
      ) : matchingFamilies.length === 0 ? (
        <div className="google-font-empty">
          {families.length === 0
            ? "The Fontshare catalog is empty. Check your internet connection and try again."
            : `No Fontshare families match “${query}”.`}
        </div>
      ) : (
        <>
          <div className="google-font-results" aria-label="Fontshare catalog">
            {visibleFamilies.map((font) => {
              const libraryFonts = libraryFontsBySlug.get(font.slug) ?? [];
              const activeCount = libraryFonts.filter((face) => face.isActivated).length;
              const isBusy = busySlug === font.slug;
              const isActive = libraryFonts.length > 0 && activeCount === libraryFonts.length;
              const isPartiallyActive = activeCount > 0 && !isActive;
              return (
                <article className={`google-font-card ${isActive ? "is-active" : ""}`} key={font.slug}>
                  <div className="google-font-card-heading">
                    <div className="google-font-family">{font.family}</div>
                    <span>{font.category || "Display"}</span>
                  </div>
                  <div
                    className="google-font-sample"
                    aria-hidden="true"
                    style={{ fontFamily: `'${font.family}', sans-serif` }}
                  >
                    Aa Bb Gg 0123
                  </div>
                  <div className="google-font-card-footer">
                    <span>
                      {font.styleCount > 0 ? `${font.styleCount} styles` : "Full family"}
                      {font.designer ? ` · ${font.designer}` : ""}
                    </span>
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
            <button
              className="settings-secondary google-font-more"
              onClick={() => setVisibleCount((count) => count + PAGE_SIZE)}
            >
              Show more ({(matchingFamilies.length - visibleCount).toLocaleString()} remaining)
            </button>
          )}
        </>
      )}

      <p className="google-font-attribution">
        All Fontshare fonts are 100% free for personal and commercial projects under the Indian Type Foundry Free Font License. Files and licenses are saved locally on first activation.
      </p>
    </div>
  );
}
