type RuntimeTranslate = (key: string, vars?: Record<string, string | number>) => string;

let translator: RuntimeTranslate | null = null;

export function setRuntimeTranslator(next: RuntimeTranslate | null): void {
  translator = next;
}

export function runtimeTranslate(key: string, vars?: Record<string, string | number>): string {
  return translator ? translator(key, vars) : key;
}
