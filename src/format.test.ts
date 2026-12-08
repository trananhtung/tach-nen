import { expect, test } from "vitest";
import { bytes, fileName, hex, rgb, seconds } from "./format";

test("sizes are written the Vietnamese way", () => {
  expect(bytes(512)).toBe("512 B");
  expect(bytes(224_005_088)).toBe("213,6 MB");
  expect(bytes(972_666_916)).toBe("927,6 MB");
});

test("the file name is the last part of a path on any system", () => {
  expect(fileName("/Ảnh/cưới 01.jpg")).toBe("cưới 01.jpg");
  expect(fileName("C:\\Ảnh\\cưới 01.jpg")).toBe("cưới 01.jpg");
});

test("durations are in seconds", () => {
  expect(seconds(5300)).toBe("5,3 giây");
});

test("colours survive the trip to hex and back", () => {
  expect(hex([25, 195, 125])).toBe("#19c37d");
  expect(rgb("#19c37d")).toEqual([25, 195, 125]);
  expect(rgb(hex([0, 0, 9]))).toEqual([0, 0, 9]);
});
