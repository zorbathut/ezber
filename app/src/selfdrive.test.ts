import { describe, expect, it } from "vitest";
import { selfdriveScriptLogged, selfdriveScriptParse } from "./selfdrive";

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
      package: undefined,
      cards: 10,
      port: undefined,
      code: undefined,
    });
    expect(selfdriveScriptParse("stage4:learn=yes").learn).toBe(true);
    expect(selfdriveScriptParse("indicator").name).toBe("indicator");
    expect(selfdriveScriptParse("home").name).toBe("home");
    expect(selfdriveScriptParse("browse").name).toBe("browse");
    for (const refused of ["stage4:import=collection.anki2", "stage4:import=", "stage4:import=no", "stage4:imports=/c", "stage4:import", "stage5"]) {
      expect(() => selfdriveScriptParse(refused), refused).toThrow();
    }
  });

  it("takes the deck script's package and collection, both absolute paths, which it needs", () => {
    const script = selfdriveScriptParse("deck:package=/s/deck.apkg:import=/s/collection.anki2");
    expect([script.name, script.package, script.import]).toEqual(["deck", "/s/deck.apkg", "/s/collection.anki2"]);
    for (const refused of ["deck", "deck:package=/s/deck.apkg", "deck:import=/s/collection.anki2", "deck:package=deck.apkg:import=/s/collection.anki2"]) {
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

  it("takes the sync script's server port and setup code, which it needs, and logs the script without the code", () => {
    const script = selfdriveScriptParse("sync:port=8470:code=test-code-1234");
    expect([script.port, script.code]).toEqual([8470, "test-code-1234"]);
    for (const refused of [
      "sync:code=c",
      "sync:port=8470",
      "sync:port=8470:code=",
      "sync:port=0:code=c",
      "sync:port=70000:code=c",
      "sync:port=http://x:code=c",
      "sync:port=:code=c",
    ]) {
      expect(() => selfdriveScriptParse(refused), refused).toThrow();
    }
    for (const text of ["sync:port=8470:code=test-code-1234", "sync:code=test-code-1234:port=8470"]) {
      const logged = selfdriveScriptLogged(text);
      expect(logged).not.toContain("test-code-1234");
      expect(logged).toContain("port=8470");
    }
    expect(selfdriveScriptLogged("stage4:threshold=0.8")).toBe("stage4:threshold=0.8");
  });
});
