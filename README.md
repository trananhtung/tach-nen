# Tách Nền

Phần mềm tách nền ảnh cho Windows, macOS và Linux. Ảnh được xử lý ngay trên máy, không tải lên mạng.

## Cách dùng

1. Kéo ảnh hoặc thư mục vào cửa sổ.
2. Chọn model. Lần đầu dùng một model, bấm **Tải model**; sau đó dùng được khi không có mạng.
3. Bấm **Tách nền**. Kết quả nằm trong thư mục `tach-nen` cạnh ảnh gốc, hoặc nơi bạn chọn.
4. Bấm vào một ảnh trong danh sách và kéo thanh giữa khung hình để so ảnh gốc với kết quả.

| Model | Dung lượng tải | Hợp với |
|---|---|---|
| Nhanh | 214 MB | Ảnh sản phẩm, vật có viền rõ |
| Chuẩn | 928 MB | Người, cảnh phức tạp |
| Viền mềm | 928 MB | Tóc bay, lông thú, vải voan |

- Không bao giờ ghi đè file có sẵn; trùng tên thì thêm ` (2)`, ` (3)`.
- Nền mới có thể trong suốt, trắng hoặc một màu tuỳ chọn. Lưu thành PNG, WebP (không mất dữ liệu) hoặc JPG.
- Ảnh được xoay đúng chiều theo EXIF và giữ hồ sơ màu (ICC) của ảnh gốc.

## Vì sao viền sạch

Model chỉ nhìn ảnh ở 1024×1024. Hai bước sau đó làm việc trên ảnh đủ kích thước:

1. **Bám viền theo ảnh gốc.** Quanh mỗi điểm ảnh, độ trong gần như là hàm tuyến tính của màu. Phần chi tiết ảnh bị mất khi thu nhỏ cho model được dùng để chỉnh lại mặt nạ ở kích thước thật, trong giới hạn những gì model trả lời ở vùng lân cận. Đo bằng `--coarse 256` trên hai ảnh mẫu, sai số ở vùng viền giảm khoảng 44% so với phóng to thông thường.
2. **Khử màu nền ám vào viền.** Điểm ảnh ở viền là hỗn hợp của vật và nền cũ. Màu thật của vật được ước lượng theo Germer và cộng sự (2020) rồi thay vào, nên không còn quầng màu nền cũ khi đặt lên nền mới. Điểm ảnh đặc hoàn toàn không bị đổi.

## Công nghệ

Rust (edition 2024), Tauri 2, React 19, TypeScript, Vite. Model BiRefNet (MIT) chạy bằng ONNX Runtime qua crate `ort`. Xem [THIRD-PARTY.md](THIRD-PARTY.md).

Model chạy trên CPU: khoảng 5 đến 10 giây mỗi ảnh trên Apple M5. Core ML không biên dịch được mạng này; tăng tốc GPU (DirectML, CUDA) chưa có.

## Phát triển

```bash
npm ci
npm run tauri dev
cargo test -p tachnen-core
```

Thử pipeline không cần cửa sổ, in thời gian từng bước:

```bash
cargo run --release -p tachnen-core --example cut -- <thư mục model> general vao.jpg ra.png
```

`npm run dev` mở giao diện trong trình duyệt với dữ liệu giả; thêm `?open` vào địa chỉ để có sẵn danh sách ảnh.

Model nằm trong thư mục dữ liệu của app (`models/`): `~/Library/Application Support/io.github.trananhtung.tachnen` trên macOS, `%APPDATA%\io.github.trananhtung.tachnen` trên Windows, `~/.local/share/io.github.trananhtung.tachnen` trên Linux.

Trên macOS cần Xcode Command Line Tools và macOS 13.4 trở lên (yêu cầu của ONNX Runtime).

## Phát hành

Đẩy tag `vX.Y.Z` để GitHub Actions test, build bộ cài cho ba hệ điều hành, dùng chính app vừa build để tách nền một ảnh, rồi phát hành.

Bộ cài chưa có chữ ký số. Windows SmartScreen sẽ cảnh báo: bấm **More info** rồi **Run anyway**. Trên macOS, bấm chuột phải vào app và chọn **Open** ở lần mở đầu.
