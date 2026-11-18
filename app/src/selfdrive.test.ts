import { describe, expect, it } from "vitest";
import { selfdriveScriptParse } from "./selfdrive";

describe("the self-drive script", () => {
  it("imports only from a collection named in the script, by an absolute path", () => {
    expect(selfdriveScriptParse("stage4").import).toBeUndefined();
    expect(selfdriveScriptParse("stage4:import=/tmp/scratch/collection.anki2").import).toBe("/tmp/scratch/collection.anki2");
    expect(selfdriveScriptParse("stage4:threshold=0.8:hold=yes:handover=17")).toEqual({
      name: "stage4",
      threshold: "0.8",
      handover: "17",
      hold: true,
      learn: false,
      import: undefined,
      cards: 10,
      port: undefined,
    });
    expect(selfdriveScriptParse("stage4:learn=yes").learn).toBe(true);
    expect(selfdriveScriptParse("indicator").name).toBe("indicator");
    expect(selfdriveScriptParse("home").name).toBe("home");
    for (const refused of ["stage4:import=collection.anki2", "stage4:import=", "stage4:import=no", "stage4:imports=/c", "stage4:import", "stage5"]) {
      expect(() => selfdriveScriptParse(refused), refused).toThrow();
    }
  });

  it("takes the frame script's number of cards as a whole number, at least one", () => {
    expect(selfdriveScriptParse("frame").cards).toBe(10);
    expect(selfdriveScriptParse("frame:cards=3").cards).toBe(3);
    for (const refused of ["frame:cards=0", "frame:cards=two", "frame:cards=1.5", "frame:cards="]) {
      expect(() => selfdriveScriptParse(refused), refused).toThrow();
    }
  });

  it("takes the sync script's server port, which it needs", () => {
    expect(selfdriveScriptParse("sync:port=8470").port).toBe(8470);
    for (const refused of ["sync", "sync:port=0", "sync:port=70000", "sync:port=http://x", "sync:port="]) {
      expect(() => selfdriveScriptParse(refused), refused).toThrow();
    }
  });
});
