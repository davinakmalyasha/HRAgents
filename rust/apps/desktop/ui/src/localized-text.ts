import { hasString, type Translate, type TranslateVars } from "./i18n";
import type { BriefingItem, Notification, Reminder } from "./types";

function localized(t: Translate, key: string, vars: TranslateVars | undefined, fallback: string): string {
  return hasString(key) ? t(key, vars) : fallback;
}

export function reminderTitle(item: Reminder | Notification, t: Translate): string {
  return localized(t, `reminder_${item.code}_title`, item.params, item.title);
}

export function reminderDetail(item: Reminder | Notification, t: Translate): string {
  return localized(t, `reminder_${item.code}_detail`, item.params, item.detail);
}

export function briefingText(item: BriefingItem, t: Translate): string {
  return localized(t, `briefing_${item.code}`, item.params, item.text);
}
