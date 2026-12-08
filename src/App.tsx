import { type CSSProperties, useCallback, useEffect, useRef, useState } from "react";
import { type Background, type Download, type Format, type Item, type ModelId, type ModelStatus, type Report, api } from "./api";
import { bytes, fileName, hex, rgb, seconds } from "./format";

interface Row {
  item: Item;
  report: Report | null;
}

type Ground = "transparent" | "white" | "custom";

/** What the user chose; `ground` and `colour` become the background sent to the backend. */
interface Settings {
  model: ModelId;
  refineEdges: boolean;
  decontaminate: boolean;
  ground: Ground;
  colour: [number, number, number];
  format: Format;
}

const MODELS: { value: ModelId; label: string; hint: string }[] = [
  { value: "lite", label: "Nhanh", hint: "Model nhỏ. Hợp với ảnh sản phẩm, vật có viền rõ." },
  { value: "general", label: "Chuẩn", hint: "Chính xác hơn với người và cảnh phức tạp." },
  { value: "matting", label: "Viền mềm", hint: "Giữ độ trong của tóc bay, lông thú, vải voan." },
];

const GROUNDS: { value: Ground; label: string }[] = [
  { value: "transparent", label: "Trong suốt" },
  { value: "white", label: "Trắng" },
  { value: "custom", label: "Màu khác" },
];

const FORMATS: { value: Format; label: string }[] = [
  { value: "png", label: "PNG" },
  { value: "webp", label: "WebP" },
  { value: "jpg", label: "JPG" },
];

const isFinal = (r: Report | null) => r?.state === "done" || r?.state === "failed";

function load<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    return raw ? { ...fallback, ...JSON.parse(raw) } : fallback;
  } catch {
    return fallback;
  }
}

/** The colour behind the subject, or null for none. JPG cannot be transparent, so it gets white. */
function backdrop(s: Settings): [number, number, number] | null {
  if (s.ground === "custom") return s.colour;
  if (s.ground === "white" || s.format === "jpg") return [255, 255, 255];
  return null;
}

/** A reduced copy of the picture at `path` for showing, freed when no longer shown. */
function usePreview(path: string | null): string | null {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    setUrl(null);
    if (!path) return;
    let made: string | null = null;
    let stale = false;
    api
      .preview(path)
      .then((u) => {
        if (stale) URL.revokeObjectURL(u);
        else setUrl((made = u));
      })
      .catch(() => {});
    return () => {
      stale = true;
      if (made) URL.revokeObjectURL(made);
    };
  }, [path]);
  return url;
}

export function App() {
  const [rows, setRows] = useState<Row[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [running, setRunning] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [hover, setHover] = useState(false);
  const [message, setMessage] = useState("");
  const [outDir, setOutDir] = useState<string | null>(null);
  const [models, setModels] = useState<ModelStatus[]>([]);
  const [download, setDownload] = useState<Download | null>(null);
  const [settings, setSettings] = useState<Settings>(() =>
    load("options", {
      model: "general",
      refineEdges: true,
      decontaminate: true,
      ground: "transparent",
      colour: [25, 195, 125],
      format: "png",
    }),
  );
  /** Paths of the current run, in the order the backend reports them. */
  const queue = useRef<string[]>([]);
  const busy = useRef(false);

  useEffect(() => localStorage.setItem("options", JSON.stringify(settings)), [settings]);

  const add = useCallback(async (paths: string[]) => {
    if (paths.length === 0) return;
    if (busy.current) {
      setMessage("Đang tách nền. Hãy thêm ảnh sau khi xong.");
      return;
    }
    const found = await api.scan(paths);
    setMessage(found.length === 0 ? "Không tìm thấy ảnh JPG, PNG, WebP, BMP hoặc TIFF nào." : "");
    setRows((old) => {
      const known = new Set(old.map((r) => r.item.path));
      return [...old, ...found.filter((i) => !known.has(i.path)).map((item) => ({ item, report: null }))];
    });
    setSelected((old) => old ?? found[0]?.path ?? null);
  }, []);

  useEffect(() => {
    void api.modelStatus().then(setModels, (e) => setMessage(String(e)));
    void api.opened().then(add);
    const offs = [
      api.onDrop(add, (s) => setHover(s === "over")),
      api.onProgress(({ index, report }) => {
        const path = queue.current[index];
        setRows((old) => old.map((r) => (r.item.path === path ? { ...r, report } : r)));
      }),
      api.onFinished(() => {
        busy.current = false;
        setRunning(false);
        setStopping(false);
      }),
      api.onDownload((d) => setDownload((old) => (old ? d : old))),
    ];
    return () => offs.forEach((off) => off());
  }, [add]);

  const change = (patch: Partial<Settings>) => {
    setSettings((s) => ({ ...s, ...patch }));
    // Earlier results no longer match the settings.
    setRows((old) => old.map((r) => ({ ...r, report: null })));
  };

  const model = models.find((m) => m.id === settings.model);
  const pending = rows.filter((r) => !isFinal(r.report));
  const done = rows.flatMap((r) => (r.report?.state === "done" ? [r.report] : []));
  const failed = rows.filter((r) => r.report?.state === "failed").length;
  const count = rows.length;
  const shown = rows.find((r) => r.item.path === selected) ?? rows[0];
  const behind = backdrop(settings);

  const start = async () => {
    const items = pending.map((r) => r.item);
    if (items.length === 0 || busy.current) return;
    busy.current = true;
    queue.current = items.map((i) => i.path);
    setMessage("");
    setRunning(true);
    const background: Background = behind ? { kind: "color", rgb: behind } : { kind: "transparent" };
    const { model, refineEdges, decontaminate, format } = settings;
    try {
      await api.start(items, outDir, { model, refineEdges, decontaminate, background, format });
    } catch (e) {
      busy.current = false;
      setRunning(false);
      setMessage(String(e));
    }
  };

  const stop = () => {
    setStopping(true);
    void api.cancel();
  };

  const fetchModel = async () => {
    if (!model || download) return;
    setMessage("");
    setDownload({ model: model.id, received: 0, total: model.size });
    try {
      await api.download(model.id);
      setModels(await api.modelStatus());
    } catch (e) {
      setMessage(String(e));
    }
    setDownload(null);
  };

  const clear = () => {
    setRows([]);
    setSelected(null);
    setMessage("");
  };

  const pickFiles = async () => add(await api.pickFiles());
  const pickFolder = async () => {
    const dir = await api.pickFolder("Chọn thư mục ảnh");
    if (dir) await add([dir]);
  };
  const pickOutput = async () => {
    const dir = await api.pickFolder("Chọn nơi lưu ảnh đã tách nền");
    if (dir) setOutDir(dir);
  };
  const reveal = async (path: string) => {
    try {
      await api.reveal(path);
    } catch {
      setMessage("Không mở được thư mục. File có thể đã bị chuyển đi.");
    }
  };

  const first = done[0];
  const locked = running || download !== null;

  return (
    <div className="app" data-hover={hover || undefined}>
      <main className="work">
        {!shown ? (
          <section className="drop">
            <div className="drop-art" aria-hidden="true">
              <i />
              <i />
            </div>
            <h1>Kéo ảnh hoặc thư mục vào đây</h1>
            <p>JPG, PNG, WebP, BMP, TIFF. Ảnh được xử lý ngay trên máy, bản gốc không bị thay đổi.</p>
            <div className="actions">
              <button type="button" className="primary" onClick={pickFiles}>
                Chọn ảnh
              </button>
              <button type="button" onClick={pickFolder}>
                Chọn thư mục
              </button>
            </div>
          </section>
        ) : (
          <>
            <header className="bar">
              <h1>{count} ảnh</h1>
              <span className="grow" />
              <button type="button" onClick={pickFiles} disabled={running}>
                Thêm ảnh
              </button>
              <button type="button" onClick={pickFolder} disabled={running}>
                Thêm thư mục
              </button>
              <button type="button" onClick={clear} disabled={running}>
                Xoá danh sách
              </button>
            </header>
            <Viewer key={shown.item.path} row={shown} ground={behind ? hex(behind) : null} />
            <ul className="list">
              {rows.map((r) => (
                <RowView
                  key={r.item.path}
                  row={r}
                  current={r === shown}
                  onSelect={setSelected}
                  onReveal={reveal}
                />
              ))}
            </ul>
          </>
        )}
        {message && (
          <p className="message" role="status">
            {message}
          </p>
        )}
      </main>

      <aside className="panel">
        <fieldset disabled={locked}>
          <legend>Model</legend>
          {MODELS.map((m) => {
            const status = models.find((s) => s.id === m.value);
            return (
              <label key={m.value} className="choice">
                <input
                  type="radio"
                  name="model"
                  checked={settings.model === m.value}
                  onChange={() => change({ model: m.value })}
                />
                <span>
                  <b>
                    {m.label}
                    <em className="num" data-installed={status?.installed || undefined}>
                      {status ? (status.installed ? "Đã tải" : bytes(status.size)) : ""}
                    </em>
                  </b>
                  <small>{m.hint}</small>
                </span>
              </label>
            );
          })}
        </fieldset>

        <fieldset disabled={locked}>
          <legend>Viền</legend>
          <label className="choice">
            <input
              type="checkbox"
              checked={settings.refineEdges}
              onChange={(e) => change({ refineEdges: e.target.checked })}
            />
            <span>
              <b>Bám viền theo ảnh gốc</b>
              <small>Viền sắc hơn khi ảnh lớn hơn kích thước model xử lý.</small>
            </span>
          </label>
          <label className="choice">
            <input
              type="checkbox"
              checked={settings.decontaminate}
              onChange={(e) => change({ decontaminate: e.target.checked })}
            />
            <span>
              <b>Khử màu nền ám vào viền</b>
              <small>Bỏ quầng màu của nền cũ quanh tóc và mép vật.</small>
            </span>
          </label>
        </fieldset>

        <fieldset disabled={locked}>
          <legend>Nền mới</legend>
          <div className="segments">
            {GROUNDS.map((g) => (
              <label key={g.value}>
                <input
                  type="radio"
                  name="ground"
                  checked={settings.ground === g.value}
                  onChange={() => change({ ground: g.value })}
                />
                <span>{g.label}</span>
              </label>
            ))}
          </div>
          {settings.ground === "custom" && (
            <label className="colour">
              <input
                type="color"
                value={hex(settings.colour)}
                onChange={(e) => change({ colour: rgb(e.target.value) })}
              />
              <span className="num">{hex(settings.colour).toUpperCase()}</span>
            </label>
          )}
        </fieldset>

        <fieldset disabled={locked}>
          <legend>Lưu thành</legend>
          <div className="segments">
            {FORMATS.map((f) => (
              <label key={f.value}>
                <input
                  type="radio"
                  name="format"
                  checked={settings.format === f.value}
                  onChange={() => change({ format: f.value })}
                />
                <span>{f.label}</span>
              </label>
            ))}
          </div>
          {settings.format === "jpg" && settings.ground === "transparent" && (
            <p className="hint">JPG không có nền trong suốt nên ảnh sẽ có nền trắng.</p>
          )}
          <div className="output">
            <span className="output-label">Lưu vào</span>
            <button type="button" className="path" onClick={pickOutput} title={outDir ?? undefined}>
              {outDir ?? "Thư mục “tach-nen” cạnh ảnh gốc"}
            </button>
            {outDir && (
              <button type="button" className="link" onClick={() => setOutDir(null)}>
                Dùng mặc định
              </button>
            )}
          </div>
        </fieldset>

        <footer className="summary" aria-live="polite">
          {download ? (
            <>
              <span>Đang tải model</span>
              <div
                className="meter"
                role="progressbar"
                aria-label="Tiến độ tải model"
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={Math.floor((download.received / download.total) * 100)}
              >
                <i style={{ "--ratio": download.received / download.total } as CSSProperties} />
              </div>
              <span className="muted num">
                {bytes(download.received)} / {bytes(download.total)}
              </span>
            </>
          ) : done.length > 0 ? (
            <>
              <strong className="num">
                {done.length}/{count}
              </strong>
              <span className="muted">
                {running ? "ảnh đã tách nền" : "ảnh đã tách nền xong"}
                {failed > 0 && `, ${failed} lỗi`}
              </span>
            </>
          ) : (
            <span className="muted">
              {running
                ? "Đang tách nền…"
                : model && !model.installed
                  ? "Model này cần tải về một lần, sau đó dùng không cần mạng."
                  : count > 0
                    ? "Sẵn sàng tách nền"
                    : "Chưa có ảnh nào"}
            </span>
          )}
          {download ? (
            <button type="button" className="big" onClick={() => void api.cancelDownload()}>
              Huỷ tải
            </button>
          ) : running ? (
            <button type="button" className="big" onClick={stop} disabled={stopping}>
              {stopping ? "Đang dừng…" : "Dừng"}
            </button>
          ) : model && !model.installed ? (
            <button type="button" className="big primary" onClick={fetchModel}>
              Tải model ({bytes(model.size)})
            </button>
          ) : pending.length > 0 || !first ? (
            <button type="button" className="big primary" onClick={start} disabled={pending.length === 0 || !model}>
              {pending.length > 0 ? `Tách nền ${pending.length} ảnh` : "Tách nền"}
            </button>
          ) : (
            <button type="button" className="big primary" onClick={() => reveal(first.output)}>
              Mở thư mục kết quả
            </button>
          )}
        </footer>
      </aside>
    </div>
  );
}

/** The chosen picture; once cut out, a divider slides between the original and the result. */
function Viewer({ row, ground }: { row: Row; ground: string | null }) {
  const done = row.report?.state === "done" ? row.report : null;
  const before = usePreview(row.item.path);
  const after = usePreview(done?.output ?? null);
  const [aspect, setAspect] = useState<number | null>(null);
  const [split, setSplit] = useState(50);
  const compare = after !== null;

  return (
    <section className="viewer">
      {before ? (
        <div
          className="frame"
          data-ready={aspect !== null || undefined}
          data-compare={compare || undefined}
          style={{ "--aspect": aspect ?? 1, "--split": `${split}%` } as CSSProperties}
        >
          {after && (
            <img
              className="after"
              src={after}
              alt="Ảnh đã tách nền"
              data-checker={ground === null || undefined}
              style={ground ? { background: ground } : undefined}
            />
          )}
          <img
            className="before"
            src={before}
            alt="Ảnh gốc"
            onLoad={(e) => setAspect(e.currentTarget.naturalWidth / e.currentTarget.naturalHeight)}
          />
          {compare && (
            <>
              <i className="divider" aria-hidden="true" />
              <input
                type="range"
                min={0}
                max={100}
                step={0.5}
                value={split}
                onChange={(e) => setSplit(Number(e.target.value))}
                aria-label="So sánh ảnh gốc và ảnh đã tách nền"
              />
              <span className="tag left">Gốc</span>
              <span className="tag right">Đã tách nền</span>
            </>
          )}
        </div>
      ) : (
        <p className="muted">Đang mở ảnh…</p>
      )}
    </section>
  );
}

const STEPS = { loading: "Đang mở model…", cutting: "Đang tách nền…", saving: "Đang lưu…" } as const;

function RowView({
  row,
  current,
  onSelect,
  onReveal,
}: {
  row: Row;
  current: boolean;
  onSelect: (path: string) => void;
  onReveal: (path: string) => void;
}) {
  const { item, report } = row;
  const done = report?.state === "done" ? report : null;
  const name = fileName(item.path);

  let status = "Chờ tách nền";
  if (report?.state === "working") status = STEPS[report.step];
  if (report?.state === "cancelled") status = "Đã dừng";
  if (report?.state === "failed") status = report.message;
  if (done) status = `Xong sau ${seconds(done.millis)}`;

  return (
    <li className="row" data-state={report?.state ?? "waiting"} data-current={current || undefined}>
      <button type="button" className="pick" onClick={() => onSelect(item.path)} aria-current={current || undefined}>
        <span className="name" title={item.path}>
          {name}
        </span>
        <span className="status" title={status}>
          {status}
        </span>
      </button>
      <span className="figures num">{done ? `${done.width} × ${done.height}` : bytes(item.size)}</span>
      <button
        type="button"
        className="link"
        disabled={!done}
        onClick={() => done && onReveal(done.output)}
        aria-label={`Xem ${name} trong thư mục`}
      >
        Xem file
      </button>
    </li>
  );
}
