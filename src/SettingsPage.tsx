import { useRef, useState } from "react";
import type { FontRoot } from "./types";
import type { AdobeApp, AppBehavior, UserSettings } from "./settings";

interface SettingsPageProps {
  settings: UserSettings;
  onChange: (changes: Partial<UserSettings>) => void;
  roots: FontRoot[];
  onAddFontFolder: () => void;
  onRemoveFontFolder: (root: FontRoot) => void;
  onAddAdobeFolder: () => void;
  selectedFontIds: string[];
  adobeApps: AdobeApp[];
  adobeAppsLoading: boolean;
  onRefreshAdobeApps: () => void;
  onBehaviorChange: (behavior: AppBehavior) => void;
}

function newId() {
  return `${Date.now()}-${Math.random().toString(36).slice(2, 9)}`;
}

export function SettingsPage({
  settings,
  onChange,
  roots,
  onAddFontFolder,
  onRemoveFontFolder,
  onAddAdobeFolder,
  selectedFontIds,
  adobeApps,
  adobeAppsLoading,
  onRefreshAdobeApps,
  onBehaviorChange,
}: SettingsPageProps) {
  const [collectionName, setCollectionName] = useState("");
  const [tagName, setTagName] = useState("");
  const importInput = useRef<HTMLInputElement>(null);

  function exportCollections() {
    const file = new Blob([JSON.stringify({ collections: settings.collections, tags: settings.tags }, null, 2)], {
      type: "application/json",
    });
    const url = URL.createObjectURL(file);
    const link = document.createElement("a");
    link.href = url;
    link.download = "fontmaster-collections.json";
    link.click();
    URL.revokeObjectURL(url);
  }

  async function importCollections(file?: File) {
    if (!file) return;
    try {
      const imported: unknown = JSON.parse(await file.text());
      if (typeof imported !== "object" || imported === null || !("collections" in imported) || !Array.isArray(imported.collections)) {
        throw new Error("The selected file does not contain a valid collections list.");
      }
      const collections = imported.collections.filter((item): item is UserSettings["collections"][number] => (
        typeof item === "object" && item !== null &&
        "id" in item && typeof item.id === "string" &&
        "name" in item && typeof item.name === "string" &&
        "fontIds" in item && Array.isArray(item.fontIds) &&
        item.fontIds.every((fontId: unknown) => typeof fontId === "string")
      ));
      if (collections.length !== imported.collections.length) {
        throw new Error("The selected file contains invalid collections.");
      }
      const tags = "tags" in imported && Array.isArray(imported.tags)
        ? imported.tags.filter((item): item is UserSettings["tags"][number] => (
          typeof item === "object" && item !== null &&
          "id" in item && typeof item.id === "string" &&
          "name" in item && typeof item.name === "string" &&
          "fontIds" in item && Array.isArray(item.fontIds) &&
          item.fontIds.every((fontId: unknown) => typeof fontId === "string")
        ))
        : settings.tags;
      if ("tags" in imported && Array.isArray(imported.tags) && tags.length !== imported.tags.length) {
        throw new Error("The selected file contains invalid tags.");
      }
      onChange({ collections, tags });
    } catch (reason) {
      window.alert(reason instanceof Error ? reason.message : String(reason));
    } finally {
      if (importInput.current) importInput.current.value = "";
    }
  }

  return (
    <div className="settings-page">
      <header className="settings-heading">
        <div>
          <div className="eyebrow">RUSUM STUDIO · FREE EDITION</div>
          <h1>Settings</h1>
          <p>Customize your local font library, preview specimens, collections, and Windows behavior.</p>
        </div>
      </header>

      <section className="settings-section">
        <h2>Root folders</h2>
        <p>FontMaster lists fonts only from folders you add. Original files stay where they are.</p>
        <div className="settings-root-list">
          {roots.length === 0 && <span className="settings-muted">No font folders added yet.</span>}
          {roots.map((root) => (
            <div className="settings-root" key={root.id}>
              <span title={root.path}>{root.path}</span>
              <small>{root.fontCount.toLocaleString()} fonts</small>
              <button onClick={() => onRemoveFontFolder(root)}>Remove</button>
            </div>
          ))}
        </div>
        <button className="settings-primary" onClick={onAddFontFolder}>Add font folder</button>
      </section>

      <section className="settings-section">
        <h2>Font display</h2>
        <label className="settings-row">
          <span>Default font size</span>
          <span className="settings-size">
            <input
              type="range"
              min="14"
              max="96"
              value={settings.defaultFontSize}
              onChange={(event) => onChange({ defaultFontSize: Number(event.target.value) })}
            />
            <strong>{settings.defaultFontSize}px</strong>
          </span>
        </label>
        <label className="settings-row">
          <span>Font list scroll speed</span>
          <select value={settings.scrollSpeed} onChange={(event) => onChange({ scrollSpeed: event.target.value as UserSettings["scrollSpeed"] })}>
            <option value="slow">Slow</option>
            <option value="normal">Normal</option>
            <option value="fast">Fast</option>
          </select>
        </label>
        <label className="settings-row">
          <span>Group fonts into families</span>
          <input
            type="checkbox"
            checked={settings.groupFamilies}
            onChange={(event) => onChange({ groupFamilies: event.target.checked })}
          />
        </label>
      </section>

      <section className="settings-section">
        <h2>Text samples</h2>
        <p>The selected default sample is shown when FontMaster opens.</p>
        <div className="settings-samples">
          {settings.samples.map((sample) => (
            <div className="settings-sample" key={sample.id}>
              <label>
                <input
                  type="radio"
                  name="default-sample"
                  checked={settings.defaultSampleId === sample.id}
                  onChange={() => onChange({ defaultSampleId: sample.id })}
                />
                <span>Default</span>
              </label>
              <textarea
                aria-label="Sample text"
                value={sample.text}
                onChange={(event) => {
                  const samples = settings.samples.map((item) => item.id === sample.id ? { ...item, text: event.target.value } : item);
                  onChange({ samples });
                }}
              />
              <button
                aria-label="Remove text sample"
                disabled={settings.samples.length <= 1}
                onClick={() => {
                  const samples = settings.samples.filter((item) => item.id !== sample.id);
                  onChange({
                    samples,
                    defaultSampleId: settings.defaultSampleId === sample.id ? samples[0].id : settings.defaultSampleId,
                  });
                }}
              >
                Remove
              </button>
            </div>
          ))}
        </div>
        <button
          className="settings-secondary"
          onClick={() => onChange({ samples: [...settings.samples, { id: newId(), text: "" }] })}
        >
          Add text sample
        </button>
      </section>

      <section className="settings-section">
        <h2>App appearance</h2>
        <label className="settings-row">
          <span>Theme</span>
          <select value={settings.theme} onChange={(event) => onChange({ theme: event.target.value as UserSettings["theme"] })}>
            <option value="system">System</option>
            <option value="light">Light</option>
            <option value="dark">Dark</option>
            <option value="black">Black</option>
          </select>
        </label>
      </section>

      <section className="settings-section">
        <h2>Collections and tags</h2>
        <p>Organize selected fonts into local collections and tags. Select fonts in the library before adding them here.</p>
        {selectedFontIds.length === 0 && <span className="settings-muted">No fonts selected in the library. Your selections are preserved while you open Settings.</span>}
        <div className="settings-name-form">
          <input aria-label="New collection name" placeholder="New collection name" value={collectionName} onChange={(event) => setCollectionName(event.target.value)} />
          <button
            className="settings-secondary"
            disabled={!collectionName.trim()}
            onClick={() => {
              const name = collectionName.trim();
              if (!name) return;
              onChange({ collections: [...settings.collections, { id: newId(), name, fontIds: [] }] });
              setCollectionName("");
            }}
          >
            Add collection
          </button>
        </div>
        <div className="settings-name-list">
          {settings.collections.map((collection) => (
            <div className="settings-name-item" key={collection.id}>
              <span>{collection.name}</span><small>{collection.fontIds.length} fonts</small>
              <button
                disabled={selectedFontIds.length === 0}
                onClick={() => onChange({
                  collections: settings.collections.map((item) => item.id === collection.id
                    ? { ...item, fontIds: [...new Set([...item.fontIds, ...selectedFontIds])] }
                    : item),
                })}
              >
                Add selected
              </button>
              <button
                disabled={selectedFontIds.length === 0}
                onClick={() => onChange({
                  collections: settings.collections.map((item) => item.id === collection.id
                    ? { ...item, fontIds: item.fontIds.filter((fontId) => !selectedFontIds.includes(fontId)) }
                    : item),
                })}
              >
                Remove selected
              </button>
              <button onClick={() => onChange({ collections: settings.collections.filter((item) => item.id !== collection.id) })}>Remove</button>
            </div>
          ))}
        </div>
        <div className="settings-name-form">
          <input aria-label="New tag name" placeholder="New tag name" value={tagName} onChange={(event) => setTagName(event.target.value)} />
          <button
            className="settings-secondary"
            disabled={!tagName.trim()}
            onClick={() => {
              const name = tagName.trim();
              if (!name) return;
              onChange({ tags: [...settings.tags, { id: newId(), name, fontIds: [] }] });
              setTagName("");
            }}
          >
            Add tag
          </button>
        </div>
        <div className="settings-name-list">
          {settings.tags.map((tag) => (
            <div className="settings-name-item" key={tag.id}>
              <span>{tag.name}</span><small>{tag.fontIds.length} fonts</small>
              <button
                disabled={selectedFontIds.length === 0}
                onClick={() => onChange({
                  tags: settings.tags.map((item) => item.id === tag.id
                    ? { ...item, fontIds: [...new Set([...item.fontIds, ...selectedFontIds])] }
                    : item),
                })}
              >
                Add selected
              </button>
              <button
                disabled={selectedFontIds.length === 0}
                onClick={() => onChange({
                  tags: settings.tags.map((item) => item.id === tag.id
                    ? { ...item, fontIds: item.fontIds.filter((fontId) => !selectedFontIds.includes(fontId)) }
                    : item),
                })}
              >
                Remove selected
              </button>
              <button onClick={() => onChange({ tags: settings.tags.filter((item) => item.id !== tag.id) })}>Remove</button>
            </div>
          ))}
        </div>
        <div className="settings-actions">
          <button className="settings-secondary" onClick={exportCollections}>Export</button>
          <button className="settings-secondary" onClick={() => importInput.current?.click()}>Import</button>
          <input
            ref={importInput}
            hidden
            type="file"
            accept="application/json,.json"
            onChange={(event) => void importCollections(event.target.files?.[0])}
          />
        </div>
      </section>

      <section className="settings-section">
        <h2>App behavior</h2>
        <p>Activated fonts stay installed and available after FontMaster closes or Windows restarts. Deactivate them here when you no longer need them. Windows-installed fonts are skipped during activation by default.</p>
        {([
          ["hideToTrayOnClose", "Hide to tray on close"],
          ["startOnSystemStart", "Start on system start"],
          ["startHidden", "Start hidden"],
          ["skipAlreadyInstalledFonts", "Skip fonts already installed in Windows"],
        ] as const).map(([key, label]) => (
          <label className="settings-row" key={label}>
            <span>{label}</span>
            <input
              type="checkbox"
              checked={settings.appBehavior[key]}
              onChange={(event) => onBehaviorChange({ ...settings.appBehavior, [key]: event.target.checked })}
              aria-label={label}
            />
          </label>
        ))}
        <label className="settings-row settings-unavailable">
          <span>Update automatically</span><input type="checkbox" disabled aria-label="Update automatically (unavailable)" />
        </label>
        <span className="settings-muted">Automatic updates are unavailable until an update feed and signed releases are configured.</span>
      </section>

      <section className="settings-section">
        <h2>Adobe auto-activation</h2>
        <p>Installed Adobe desktop applications are discovered from Windows app registrations and Adobe installation folders. Automatic missing-font activation is not implemented yet; it needs an Adobe integration to detect fonts used by open documents.</p>
        <div className="settings-actions">
          <button className="settings-secondary" onClick={onRefreshAdobeApps} disabled={adobeAppsLoading}>
            {adobeAppsLoading ? "Scanning..." : "Refresh installed apps"}
          </button>
          <button className="settings-secondary" onClick={onAddAdobeFolder}>Add app folder manually</button>
        </div>
        {adobeApps.length === 0 && !adobeAppsLoading && <span className="settings-muted">No Adobe desktop applications were detected. Refresh to scan again.</span>}
        <div className="settings-name-list">
          {adobeApps.map((app) => (
            <div className="settings-name-item" key={app.id}>
              <span title={app.location ?? app.name}>{app.name}</span>
              <small>{app.version || "Installed"}{app.location ? ` · ${app.location}` : ""}</small>
            </div>
          ))}
          {settings.adobePaths.map((path) => (
            <div className="settings-name-item" key={path}>
              <span title={path}>{path}</span><small>Added manually</small>
              <button onClick={() => onChange({ adobePaths: settings.adobePaths.filter((item) => item !== path) })}>Remove</button>
            </div>
          ))}
        </div>
        <label className="settings-row settings-unavailable">
          <span>Auto-activate missing fonts</span><input type="checkbox" disabled aria-label="Auto-activate missing fonts (unavailable)" />
        </label>
        <span className="settings-muted">This option is disabled because app discovery alone cannot tell which fonts an Adobe document needs.</span>
      </section>

      <section className="settings-section settings-about">
        <h2>About &amp; Copyright</h2>
        <p style={{ marginBottom: 6 }}>
          <strong>RUSUM FONTS</strong> — Free Local-First Font Manager engineered by <strong>RUSUM STUDIO</strong>. No license key or subscription required.
        </p>
        <div className="settings-copyright">© 2026–2027 RUSUM STUDIO. All Rights Reserved.</div>
      </section>
    </div>
  );
}
