import { Check } from "lucide-react";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import {
  applyReducedMotion,
  applyTheme,
  readReducedMotion,
  readThemePreference,
  type ThemePreference,
} from "../../app/theme";
import { Skeleton } from "../../components/Skeleton";
import { ipc, isNativeRuntime } from "../../ipc/client";
import "./settings.css";

const THEMES: { value: ThemePreference; label: string }[] = [
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
  { value: "system", label: "System" },
];

function About() {
  const native = isNativeRuntime();
  const info = useQuery({ queryKey: ["app-info"], queryFn: ipc.appInfo, enabled: native });

  let versions;
  if (info.data) {
    versions = (
      <>
        <dt>App</dt>
        <dd>{info.data.app}</dd>
        <dt>Engine</dt>
        <dd>{info.data.engine}</dd>
        <dt>Features</dt>
        <dd>{info.data.featureSchema}</dd>
      </>
    );
  } else if (!native) {
    versions = (
      <>
        <dt>Versions</dt>
        <dd>Shown in the desktop app</dd>
      </>
    );
  } else if (info.isError) {
    versions = (
      <>
        <dt>Versions</dt>
        <dd>Not available</dd>
      </>
    );
  } else {
    versions = (
      <>
        <dt>Versions</dt>
        <dd>
          <Skeleton width={140} height={10} />
        </dd>
      </>
    );
  }

  return (
    <dl className="sm-about">
      {versions}
      <dt>Analysis</dt>
      <dd>Runs on this computer. Nothing is uploaded.</dd>
    </dl>
  );
}

/** Preferences. Each theme is shown as itself, in its own ground and ink. */
export function SettingsPage() {
  const [theme, setTheme] = useState<ThemePreference>(readThemePreference);
  const [reduced, setReduced] = useState(readReducedMotion);

  return (
    <div className="sm-page">
      <header className="sm-page-header">
        <h1 className="sm-page-title">Settings</h1>
      </header>

      <div className="sm-settings">
        <div className="sm-setting">
          <h2 className="sm-setting-name" id="appearance-label">
            Appearance
          </h2>
          <div className="sm-themes" role="radiogroup" aria-labelledby="appearance-label">
            {THEMES.map((option) => (
              <label key={option.value} className="sm-theme" data-theme-choice={option.value}>
                <input
                  type="radio"
                  name="theme"
                  value={option.value}
                  checked={theme === option.value}
                  onChange={() => {
                    setTheme(option.value);
                    applyTheme(option.value);
                  }}
                />
                {option.label}
                <span className="sm-theme-check" aria-hidden="true">
                  <Check size={20} strokeWidth={3} />
                </span>
              </label>
            ))}
          </div>
          <p className="sm-setting-help">System follows your operating system.</p>
        </div>

        <div className="sm-setting">
          <div className="sm-setting-row">
            <label className="sm-setting-name" htmlFor="reduce-motion">
              Reduce motion
            </label>
            <input
              id="reduce-motion"
              className="sm-switch"
              type="checkbox"
              role="switch"
              aria-describedby="reduce-motion-help"
              checked={reduced}
              onChange={(e) => {
                setReduced(e.target.checked);
                applyReducedMotion(e.target.checked);
              }}
            />
          </div>
          <p className="sm-setting-help" id="reduce-motion-help">
            Discs no longer travel from page to page, and loading is still. Your system setting is
            always respected.
          </p>
        </div>

        <div className="sm-setting">
          <h2 className="sm-setting-name">About</h2>
          <p className="sm-setting-help">SonicMirror is local-first and works offline.</p>
          <About />
        </div>
      </div>
    </div>
  );
}
