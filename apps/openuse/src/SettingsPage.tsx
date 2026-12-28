import type { ReactNode } from "react";
import { claudeText, t } from "./i18n";
import { Icon } from "./icons";
import { Connect, MODELS, modelName } from "./Conversation";
import type { ClaudeStatus, Level, Look, Settings } from "./types";

export function SettingsPage({ settings, claude, look, version, onChange, onBack }: {
  settings: Settings; claude: ClaudeStatus; look: Look; version: string; onChange: (change: Partial<Settings>) => void; onBack: () => void;
}) {
  const noGlass = !look.glass && settings.material !== "solid";
  return (
    <div className="settings">
      <div className="column">
        <header><button className="ghost" aria-label={t("Back")} onClick={onBack}><Icon name="back" /></button><h1>{t("Settings")}</h1></header>

        <h2>{t("Claude")}</h2>
        <div className="group">
          <Row title={t("Claude plan")} note={claude.version ? `${claudeText(claude.state)} · ${t("Version {v}", { v: claude.version })}` : claudeText(claude.state)}>
            {claude.state === "ready" ? <span className="dot ready" /> : null}
          </Row>
          {claude.state !== "ready" && claude.state !== "checking" && <div className="group-more"><Connect claude={claude} bare /></div>}
          <Row title={t("Model")} note={t("Faster models answer sooner. More capable ones manage harder tasks.")}>
            <Choice label={t("Model")} value={settings.model} options={MODELS.map(([id]) => [id, modelName(id)])} onChange={(model) => onChange({ model })} />
          </Row>
          <Row title={t("Window pictures")} note={t("Send Claude a picture of the window when the list of buttons is not enough.")}>
            <Switch label={t("Window pictures")} on={settings.pictures === "auto"} onChange={(on) => onChange({ pictures: on ? "auto" : "never" })} />
          </Row>
          <Row title={t("Where Claude Code is")} note={t("Leave empty to find it automatically.")}>
            <input className="path" dir="ltr" defaultValue={settings.claudePath} placeholder={claude.program || "claude.exe"} aria-label={t("Where Claude Code is")} spellCheck={false}
              onBlur={(event) => { if (event.target.value.trim() !== settings.claudePath) onChange({ claudePath: event.target.value.trim() }); }} onKeyDown={(event) => { if (event.key === "Enter") event.currentTarget.blur(); }} />
          </Row>
        </div>

        <h2>{t("Appearance")}</h2>
        <div className="group">
          <Row title={t("Language")}><Choice label={t("Language")} value={settings.language} options={[["en", "English"], ["fa", "فارسی"]]} onChange={(language) => onChange({ language: language as Settings["language"] })} /></Row>
          <Row title={t("Mode")}><Choice label={t("Mode")} value={settings.theme} options={[["system", t("System")], ["light", t("Light")], ["dark", t("Dark")]]} onChange={(theme) => onChange({ theme })} /></Row>
          <Row title={t("Window material")} note={noGlass ? t("This version of Windows, or its transparency setting, does not allow window materials.") : undefined}>
            <Choice label={t("Window material")} value={settings.material} options={[["mica", "Mica"], ["tabbed", "Tabbed"], ["acrylic", "Acrylic"], ["solid", t("Solid")]]} onChange={(material) => onChange({ material })} />
          </Row>
          <Row title={t("Animations")}><Choice label={t("Animations")} value={settings.motion} options={[["system", t("System")], ["full", t("On")], ["off", t("Off")]]} onChange={(motion) => onChange({ motion })} /></Row>
          <Row title={t("Step aside while working")} note={t("Minimise this window and show a small panel instead.")}>
            <Switch label={t("Step aside while working")} on={settings.stepAside} onChange={(stepAside) => onChange({ stepAside })} />
          </Row>
        </div>

        <h2>{t("Apps")}</h2>
        <p className="quiet">{t("What OpenUse may do in each app. It always asks before deleting, sending or buying.")}</p>
        <div className="group">
          {settings.permissions.map((permission) => (
            <Row key={permission.identity} title={permission.app}>
              <Choice label={permission.app} value={permission.level} options={[["ALLOW", t("Allowed")], ["ASK", t("Ask")], ["DENY", t("Blocked")]]}
                onChange={(level) => onChange({ permissions: settings.permissions.map((item) => item.identity === permission.identity ? { ...item, level: level as Level } : item) })} />
              <button className="ghost" aria-label={`${t("Remove")}: ${permission.app}`} title={t("Remove")} onClick={() => onChange({ permissions: settings.permissions.filter((item) => item.identity !== permission.identity) })}><Icon name="x" size={12} /></button>
            </Row>
          ))}
          <div className="group-more quiet">{t("Command lines, the registry and password managers are always blocked.")}</div>
        </div>

        <h2>{t("About")}</h2>
        <div className="group"><Row title={`OpenUse ${version}`} note={t("Window control is based on Freefall (MIT).")} /></div>
      </div>
    </div>
  );
}

function Row({ title, note, children }: { title: string; note?: string; children?: ReactNode }) {
  return <div className="setting"><div><strong><bdi>{title}</bdi></strong>{note && <small>{note}</small>}</div><div className="control">{children}</div></div>;
}

function Choice({ label, value, options, onChange }: { label: string; value: string; options: ReadonlyArray<readonly [string, string]>; onChange: (value: string) => void }) {
  const all = options.some(([id]) => id === value) ? options : [...options, [value, value] as const];
  return (
    <div className="choice" role="radiogroup" aria-label={label}>
      {all.map(([id, name]) => <button key={id} role="radio" aria-checked={id === value} onClick={() => { if (id !== value) onChange(id); }}>{name}</button>)}
    </div>
  );
}

function Switch({ label, on, onChange }: { label: string; on: boolean; onChange: (on: boolean) => void }) {
  return <button className="switch" role="switch" aria-checked={on} aria-label={label} onClick={() => onChange(!on)}><span /></button>;
}
