# File Shuttle 🚀

Ứng dụng macOS viết bằng Rust để duyệt, xem trước và truyền tệp giữa Mac và Android qua USB hoặc Wi-Fi.

## Cách hoạt động

- Chọn thiết bị rồi mở **Duyệt tệp** (`⌘2`). Khung trái hiển thị thư mục trên Mac, khung phải hiển thị thư mục trên Android.
- Chọn một hoặc nhiều tệp, thư mục rồi kéo sang khung đích hoặc dùng **Gửi lên Android** và **Lấy về Mac**.
- Mở **Cài đặt** (`⌘,`) → **Ngôn ngữ** để chọn **Tiếng Việt** hoặc **English**. Ứng dụng ghi nhớ lựa chọn cho lần mở sau.

## Xem trước

Bấm một lần vào tệp trên Mac hoặc Android để xem ngay dưới danh sách. Bấm tệp khác hoặc dùng `↑` và `↓` để đổi tệp. Nút **×** ở góc phải đóng khung xem trước. Nhấp đúp để mở tệp bằng ứng dụng mặc định.

Chọn **Phóng to** hoặc nhấn phím cách để xem trong cửa sổ nổi. Dùng `←` và `→` để chuyển tệp. Bấm ra ngoài, bấm **×**, nhấn `Esc` hoặc phím cách để trở về khung bên dưới danh sách. Khi chọn nhiều tệp, nhấn phím cách để duyệt riêng các tệp đã chọn. Đóng cửa sổ nổi để trở về nhóm đã chọn.

- Ảnh, PDF và tài liệu văn phòng dùng Quick Look của macOS. Với Android, File Shuttle tạo bản sao tạm tối đa 128 MiB mỗi tệp và dọn khi chuyển tệp hoặc đóng bản xem trước.
- Video và âm thanh dùng trình phát của macOS. Khi xem từ Android, trình phát đọc từng đoạn theo nhu cầu, kể cả khi tua. Định dạng và codec hỗ trợ phụ thuộc vào macOS.
- Văn bản, mã nguồn, Markdown, JSON, CSV và nhật ký hiển thị 256 KiB đầu tiên. Hỗ trợ UTF-8 và UTF-16 có dấu BOM. **Sao chép văn bản** sao chép phần đang được xem trước.
- **Xem nhanh** mở Quick Look trong cửa sổ riêng. Với tệp trên Android, thao tác này sẽ gắn ổ trong Finder nếu cần.

## Yêu cầu

- Cần Rust và công cụ dòng lệnh Xcode để build từ mã nguồn.
- Với MTP, mở khóa Android và chọn **Truyền tệp** trong tùy chọn USB.
- Với ADB, cài Android SDK Platform-Tools và bật **USB debugging** hoặc **Wireless debugging**. Có thể đặt biến môi trường `FILE_SHUTTLE_ADB` nếu cần chỉ định đường dẫn tới `adb`.

## Build & chạy

```bash
cargo build --release
./target/release/file-shuttle          # chạy trực tiếp
bash scripts/make_app.sh                # đóng gói thành "File Shuttle.app"
open "File Shuttle.app"                 # chạy như app macOS
```
