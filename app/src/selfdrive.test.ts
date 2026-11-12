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
    });
    expect(selfdriveScriptParse("stage4:learn=yes").learn).toBe(true);
    expect(selfdriveScriptParse("indicator").name).toBe("indicator");
    for (const refused of ["stage4:import=collection.anki2", "stage4:import=", "stage4:import=no", "stage4:imports=/c", "stage4:import", "stage5"]) {
      expect(() => selfdriveScriptParse(refused), refused).toThrow();
    }
  });
});
