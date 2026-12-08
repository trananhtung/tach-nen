import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";

export type ModelId = "lite" | "general" | "matting";
export type Format = "png" | "webp" | "jpg";
export type Background = { kind: "transparent" } | { kind: "color"; rgb: [number, number, number] };

export interface Options {
  model: ModelId;
  refineEdges: boolean;
  decontaminate: boolean;
  background: Background;
  format: Format;
}

export interface Item {
  path: string;
  base: string;
  subdir: string;
  size: number;
}

export type Step = "loading" | "cutting" | "saving";

export type Report =
  | { state: "working"; step: Step }
  | { state: "done"; output: string; width: number; height: number; millis: number }
  | { state: "failed"; message: string }
  | { state: "cancelled" };

export interface Progress {
  index: number;
  report: Report;
}

export interface ModelStatus {
  id: ModelId;
  size: number;
  installed: boolean;
}

export interface Download {
  model: ModelId;
  received: number;
  total: number;
}

export type DropState = "over" | "leave";

export interface Api {
  scan(paths: string[]): Promise<Item[]>;
  /** Pictures and folders the app was started with. */
  opened(): Promise<string[]>;
  modelStatus(): Promise<ModelStatus[]>;
  /** False when the download was cancelled. */
  download(model: ModelId): Promise<boolean>;
  cancelDownload(): Promise<void>;
  start(items: Item[], outDir: string | null, options: Options): Promise<void>;
  cancel(): Promise<void>;
  /** An object URL of a reduced copy of the picture; the caller revokes it. */
  preview(path: string): Promise<string>;
  reveal(path: string): Promise<void>;
  pickFiles(): Promise<string[]>;
  pickFolder(title: string): Promise<string | null>;
  onProgress(f: (p: Progress) => void): () => void;
  onFinished(f: () => void): () => void;
  onDownload(f: (d: Download) => void): () => void;
  onDrop(drop: (paths: string[]) => void, hover: (s: DropState) => void): () => void;
}

/** Turns Tauri's async unsubscribe into a synchronous one. */
function sync(p: Promise<() => void>): () => void {
  return () => void p.then((off) => off());
}

const native: Api = {
  scan: (paths) => invoke("scan", { paths }),
  opened: () => invoke("opened"),
  modelStatus: () => invoke("model_status"),
  download: (model) => invoke("download", { model }),
  cancelDownload: () => invoke("cancel_download"),
  start: (items, outDir, options) => invoke("start", { items, outDir, options }),
  cancel: () => invoke("cancel"),
  preview: async (path) => URL.createObjectURL(new Blob([await invoke<ArrayBuffer>("preview", { path })])),
  reveal: (path) => revealItemInDir(path),
  async pickFiles() {
    const picked = await open({
      multiple: true,
      title: "Chọn ảnh",
      filters: [{ name: "Ảnh", extensions: ["jpg", "jpeg", "jfif", "png", "webp", "bmp", "tif", "tiff"] }],
    });
    return picked ?? [];
  },
  pickFolder: (title) => open({ directory: true, title }),
  onProgress: (f) => sync(listen<Progress>("progress", (e) => f(e.payload))),
  onFinished: (f) => sync(listen("finished", () => f())),
  onDownload: (f) => sync(listen<Download>("download", (e) => f(e.payload))),
  onDrop: (drop, hover) =>
    sync(
      getCurrentWebview().onDragDropEvent(({ payload }) => {
        if (payload.type === "drop") {
          hover("leave");
          drop(payload.paths);
        } else {
          hover(payload.type === "leave" ? "leave" : "over");
        }
      }),
    ),
};

/** Stand-in used only when the page is opened in a plain browser during development. */
function demo(): Api {
  let progress: (p: Progress) => void = () => {};
  let finished = () => {};
  let downloading: (d: Download) => void = () => {};
  let stop = false;
  let stopDownload = false;
  const models: ModelStatus[] = [
    { id: "lite", size: 224_005_088, installed: true },
    { id: "general", size: 972_666_916, installed: false },
    { id: "matting", size: 972_667_742, installed: false },
  ];
  const names = [
    ["Ảnh cưới Đà Lạt 014.jpg", 8_390_000],
    ["IMG_2041.jpg", 4_812_000],
    ["hỏng.jpg", 120_000],
    ["sản-phẩm-áo-dài-màu-đỏ-tên-file-rất-dài-để-thử-cắt-chữ-0001.webp", 640_000],
  ] as const;
  const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

  /** A figure on a garden-like ground, or the figure alone for a result. */
  const paint = (cut: boolean) =>
    new Promise<string>((ok) => {
      const c = document.createElement("canvas");
      c.width = 900;
      c.height = 1200;
      const g = c.getContext("2d")!;
      if (!cut) {
        const sky = g.createLinearGradient(0, 0, 0, 1200);
        sky.addColorStop(0, "#9db8a0");
        sky.addColorStop(1, "#4c6b45");
        g.fillStyle = sky;
        g.fillRect(0, 0, 900, 1200);
        g.fillStyle = "#e9dcb5";
        for (let i = 0; i < 40; i++) g.fillRect((i * 211) % 900, (i * 137) % 1200, 26, 26);
      }
      g.fillStyle = "#6b3f2a";
      g.beginPath();
      g.ellipse(450, 330, 150, 170, 0, 0, Math.PI * 2);
      g.fill();
      g.fillStyle = "#e8b995";
      g.beginPath();
      g.ellipse(450, 360, 110, 135, 0, 0, Math.PI * 2);
      g.fill();
      g.fillStyle = "#f6efe6";
      g.beginPath();
      g.moveTo(450, 480);
      g.bezierCurveTo(120, 560, 120, 1000, 90, 1200);
      g.lineTo(810, 1200);
      g.bezierCurveTo(780, 1000, 780, 560, 450, 480);
      g.fill();
      c.toBlob((b) => ok(URL.createObjectURL(b!)), "image/png");
    });

  return {
    scan: async (paths) =>
      paths.flatMap((p) => names.map(([n, size]) => ({ path: `${p}/${n}`, base: p, subdir: "", size }))),
    opened: async () => (new URLSearchParams(location.search).has("open") ? ["/Ảnh"] : []),
    modelStatus: async () => models.map((m) => ({ ...m })),
    async download(model) {
      stopDownload = false;
      const target = models.find((m) => m.id === model)!;
      for (let received = 0; received <= target.size; received += target.size / 40) {
        if (stopDownload) return false;
        downloading({ model, received: Math.round(received), total: target.size });
        await wait(120);
      }
      target.installed = true;
      return true;
    },
    cancelDownload: async () => {
      stopDownload = true;
    },
    async start(items) {
      stop = false;
      void (async () => {
        for (const [index, it] of items.entries()) {
          if (stop) {
            progress({ index, report: { state: "cancelled" } });
            continue;
          }
          if (index === 0) {
            progress({ index, report: { state: "working", step: "loading" } });
            await wait(700);
          }
          progress({ index, report: { state: "working", step: "cutting" } });
          await wait(1200);
          if (it.path.includes("hỏng")) {
            progress({ index, report: { state: "failed", message: "File ảnh bị hỏng hoặc không được hỗ trợ" } });
            continue;
          }
          progress({ index, report: { state: "working", step: "saving" } });
          await wait(300);
          progress({
            index,
            report: { state: "done", output: `${it.base}/tach-nen/${index}.png`, width: 900, height: 1200, millis: 5300 },
          });
        }
        finished();
      })();
    },
    cancel: async () => {
      stop = true;
    },
    preview: (path) => paint(path.includes("/tach-nen/")),
    reveal: async () => {},
    pickFiles: async () => ["/Ảnh"],
    pickFolder: async () => "/Kết quả",
    onProgress: (f) => {
      progress = f;
      return () => {};
    },
    onFinished: (f) => {
      finished = f;
      return () => {};
    },
    onDownload: (f) => {
      downloading = f;
      return () => {};
    },
    onDrop: () => () => {},
  };
}

export const api: Api = import.meta.env.DEV && !isTauri() ? demo() : native;
