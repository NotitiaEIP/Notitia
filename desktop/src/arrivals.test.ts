import { describe, expect, it } from "vitest";

import { arrivalLine, arrivalNews } from "./arrivals";
import type { LinkedDevice } from "./wire";

const pixel: LinkedDevice = { key: "d7", device: "phone-1", name: "Pixel de Clément" };
const iphone: LinkedDevice = { key: "e8", device: "phone-2", name: "iPhone de Zoé" };

describe("what the user hears of meetings arrived", () => {
  it("hears of the meetings of one sync together, with the name of the device that sent them", () => {
    const batch = [
      { meeting: "recorded-1", arrived: { type: "link", key: "d7" } as const },
      { meeting: "recorded-2", arrived: { type: "link", key: "d7" } as const },
    ];
    expect(arrivalNews(batch, [iphone, pixel])).toEqual({ meetings: ["recorded-1", "recorded-2"], from: "Pixel de Clément" });
  });

  // The user opened the file: the meeting it brought glows in the list, and nothing else says it came.
  it("never hears of a meeting a file brought", () => {
    expect(arrivalNews([{ meeting: "recorded-1", arrived: { type: "file" } }], [pixel])).toBeUndefined();
    const mixed = [
      { meeting: "recorded-1", arrived: { type: "file" } as const },
      { meeting: "recorded-2", arrived: { type: "link", key: "d7" } as const },
    ];
    expect(arrivalNews(mixed, [pixel])).toEqual({ meetings: ["recorded-2"], from: "Pixel de Clément" });
  });

  it("names no device once it is no longer linked, or when several sent", () => {
    expect(arrivalNews([{ meeting: "recorded-1", arrived: { type: "link", key: "f9" } }], [pixel])).toEqual({ meetings: ["recorded-1"] });
    const two = [
      { meeting: "recorded-1", arrived: { type: "link", key: "d7" } as const },
      { meeting: "recorded-2", arrived: { type: "link", key: "e8" } as const },
    ];
    expect(arrivalNews(two, [pixel, iphone])).toEqual({ meetings: ["recorded-1", "recorded-2"] });
  });

  it("counts a meeting told twice in one batch once", () => {
    const twice = [
      { meeting: "recorded-1", arrived: { type: "link", key: "d7" } as const },
      { meeting: "recorded-1", arrived: { type: "link", key: "d7" } as const },
    ];
    expect(arrivalNews(twice, [pixel])).toEqual({ meetings: ["recorded-1"], from: "Pixel de Clément" });
  });

  it("says where a row came from while it glows", () => {
    expect(arrivalLine({ type: "link", key: "d7" }, [pixel])).toBe("De Pixel de Clément");
    expect(arrivalLine({ type: "link", key: "f9" }, [pixel])).toBe("D’un autre appareil");
    expect(arrivalLine({ type: "file" }, [pixel])).toBe("Depuis un fichier");
  });
});
