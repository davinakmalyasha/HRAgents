import { describe, expect, it } from "vitest";
import { i18nParity } from "./i18n";

describe("i18n parity", () => {
  it("has every English key translated to Indonesian", () => {
    expect(i18nParity().missing).toEqual([]);
  });
});
