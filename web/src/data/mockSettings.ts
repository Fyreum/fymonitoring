// Demo-Daten für die Seite „Einstellungen“ (ohne Basecamp oder mit `?demo`).

import type { ApiAccount, ApiBasecamp, ApiBasecampConfig, ApiSessionEntry, ApiUser } from "./api";
import { LATEST_SCOUT_BUILD } from "./mock";

const MIN = 60_000;
const DAY = 86_400_000;

export const DEMO_USER: ApiUser = { name: "admin" };

const TARGETS = [
  "x86_64-unknown-linux-musl",
  "aarch64-unknown-linux-musl",
  "armv7-unknown-linux-musleabihf",
];

export function demoBasecamp(): ApiBasecamp {
  return {
    build: 132,
    protocol: 1,
    fingerprint: "sha256:3f9a6c1e0b7d24f85a1c93e6d0b4f7a28c5e1d9b6a0f3c7e2d8b4a1f6c9e0d3b",
    poll_interval_secs: 10,
    latest_scout_build: LATEST_SCOUT_BUILD,
    scout_releases: TARGETS.slice(0, 2).map((target) => ({ target, build: LATEST_SCOUT_BUILD })),
    scout_targets: TARGETS.slice(0, 2),
    auto_update_scouts: false,
  };
}

export function demoConfig(): ApiBasecampConfig {
  return {
    config_path: "/etc/fybasecamp/basecamp.toml",
    config_file: true,
    listen: "127.0.0.1:8080",
    tls: "off",
    tls_cert: null,
    data_dir: "/var/lib/fybasecamp",
    scout_dir: "/opt/fybasecamp/scout",
    poll_interval_secs: 10,
    retention_days: 7,
    retention_minute_days: 30,
    retention_hour_days: 730,
    database_bytes: 412_800_000,
    known_scout_targets: TARGETS,
  };
}

export function demoAccounts(nowMs: number): ApiAccount[] {
  return [
    {
      name: "admin",
      created_ms: nowMs - 92 * DAY,
      password_changed_ms: nowMs - 41 * DAY,
      sessions: 3,
      last_seen_ms: nowMs - 2 * MIN,
      current: true,
    },
    {
      name: "jana",
      created_ms: nowMs - 60 * DAY,
      password_changed_ms: nowMs - 60 * DAY,
      sessions: 1,
      last_seen_ms: nowMs - 5 * 60 * MIN,
      current: false,
    },
    {
      name: "bereitschaft",
      created_ms: nowMs - 14 * DAY,
      password_changed_ms: nowMs - 14 * DAY,
      sessions: 0,
      last_seen_ms: null,
      current: false,
    },
  ];
}

export function demoSessions(nowMs: number): ApiSessionEntry[] {
  return [
    {
      id: "4f1c2a9e7b3d5a60",
      created_ms: nowMs - 3 * DAY,
      last_seen_ms: nowMs - 2 * MIN,
      expires_ms: nowMs + 30 * DAY,
      user_agent:
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0",
      ip: "192.168.1.24",
      current: true,
    },
    {
      id: "a07e93b2c4d1f856",
      created_ms: nowMs - 9 * DAY,
      last_seen_ms: nowMs - 26 * 60 * MIN,
      expires_ms: nowMs + 29 * DAY,
      user_agent:
        "Mozilla/5.0 (iPhone; CPU iPhone OS 18_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Mobile/15E148 Safari/604.1",
      ip: "2001:db8:4a1::17",
      current: false,
    },
    {
      id: "c5d8e1f0a2b34967",
      created_ms: nowMs - 21 * DAY,
      last_seen_ms: nowMs - 6 * DAY,
      expires_ms: nowMs + 24 * DAY,
      user_agent: "curl/8.11.1",
      ip: "10.0.4.12",
      current: false,
    },
  ];
}
