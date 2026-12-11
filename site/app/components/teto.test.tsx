import { describe, expect, it } from "vitest";
import { isSecret, pushKey } from "./teto";

function type(keys: string[]): string {
  return keys.reduce(pushKey, "");
}

describe("teto key sequence", () => {
  it("matches the secret typed in any case", () => {
    expect(isSecret(type(["T", "e", "t", "o"]))).toBe(true);
  });

  it("matches after unrelated keys", () => {
    expect(isSecret(type([..."kasetto"]))).toBe(false);
    expect(isSecret(type([..."kasaneteto"]))).toBe(true);
  });

  it("ignores named keys like Shift", () => {
    expect(isSecret(type(["t", "Shift", "e", "t", "o"]))).toBe(true);
  });
});
