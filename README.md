# InternetGrabber

Trình quản lý tải xuống cho Windows, macOS và Linux. *(English below.)*

![Cửa sổ chính](shots/main.png)

## Tải về dùng thử

Vào mục **Releases** ở bên phải trang này và tải tệp hợp với máy của bạn:

| Máy | Tệp |
| --- | --- |
| Windows 10/11 | `InternetGrabber-windows-x64.zip` |
| macOS, chip Apple (M1 trở lên) | `InternetGrabber-macos-arm64.zip` |
| macOS, chip Intel | `InternetGrabber-macos-x64.zip` |
| Linux 64-bit | `InternetGrabber-linux-x64.tar.gz` |

Đây là bản thử nghiệm, chưa có chữ ký số, nên lần đầu mở máy sẽ cảnh báo:

- **Windows**: bấm *More info* rồi *Run anyway*.
- **macOS**: kéo chương trình vào *Applications*, mở một lần, rồi vào *System Settings > Privacy & Security* và bấm *Open Anyway*.
- **Linux**: giải nén rồi chạy `./internetgrabber`.

Bản macOS chưa được chạy thử trên máy Mac thật. Nếu bạn dùng Mac, hãy báo giúp dù nó chạy được hay không.

## Kết nối với trình duyệt

Khi có tiện ích, tệp bạn tải trong trình duyệt tự chuyển sang InternetGrabber. Bấm chuột phải vào trang để tải một liên kết, các liên kết đang bôi đen hoặc tất cả.

Trình duyệt không cho chương trình tự cài tiện ích, nên bạn thêm một lần bằng tay. Mở InternetGrabber trước, rồi vào *Tải xuống > Kết nối trình duyệt* để lấy thư mục tiện ích.

- **Chrome, Edge, Brave**: mở `chrome://extensions` (Edge: `edge://extensions`), bật *Chế độ dành cho nhà phát triển*, bấm *Tải tiện ích đã giải nén* và chọn thư mục đó. Vivaldi và các trình duyệt cùng gốc Chromium làm y như vậy.
- **Firefox 128 trở lên**: mở `about:debugging`, chọn *Firefox này*, bấm *Tải tiện ích tạm thời* và chọn `manifest.json` trong thư mục đó. Firefox quên tiện ích khi đóng, vì tiện ích chưa được Mozilla ký.
- **Safari**: chưa có tiện ích. Dùng một trình duyệt ở trên, hoặc bật tuỳ chọn *Tự tải địa chỉ vừa được sao chép vào bảng nhớ tạm* rồi sao chép liên kết.

Tiện ích đã được chạy thử trên Microsoft Edge (Windows): tải một tệp `.zip` trong trình duyệt thì tệp đó chuyển sang InternetGrabber, còn tệp `.txt` trình duyệt tự tải như thường. Chrome, Brave và Firefox chưa có trên máy thử nên chưa chạy thử, dù cách cài giống hệt.

![Kết nối trình duyệt](shots/browsers.png)

## Có gì

- Tải một tệp bằng nhiều kết nối, tạm dừng và tải tiếp
- Hàng đợi và lịch tải theo giờ, theo ngày
- Tải hàng loạt các tệp đánh số
- Nhận tệp tải từ Chrome, Edge và Firefox
- Lấy tệp từ một trang web: mở *Tác vụ > Lấy tệp từ một trang web…*, dán địa chỉ trang, chương trình liệt kê các tệp trên trang để bạn chọn
- Giới hạn tốc độ, danh mục theo loại tệp
- Tiếng Việt và tiếng Anh (*View > Language*), nền sáng và nền tối

Chưa có: tiện ích cho Safari, tải cả một trang web nhiều tầng (chỉ đọc được một trang mỗi lần), bắt video, FTP, biểu tượng khay.

## Báo lỗi

Mở mục **Issues**, bấm **New issue** và điền theo mẫu. Đừng dán mật khẩu hay liên kết riêng tư.

---

## English

A download manager for Windows, macOS and Linux: several connections per file,
pause and resume, queues, a scheduler, batch downloads, a page grabber that lists
the files a web page links to, and a speed limit.

Get a test version under **Releases**. The builds aren't signed, so Windows and
macOS warn the first time; the macOS build hasn't been run on a real Mac yet.
Please report problems under **Issues**.

Browsers don't let a program install an extension by itself, so add it once: start
InternetGrabber and open *Downloads > Browser integration* for the folder and the
steps for Chrome, Edge and Firefox. Firefox forgets the extension when it closes,
because Mozilla hasn't signed it. There is no Safari extension yet.

To build it yourself, install [Rust](https://rustup.rs) and run `cargo run --release`.
