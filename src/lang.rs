// The interface in two languages. The English text is the key, so a missing
// translation still reads well.

use std::fmt::Display;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub const LANGUAGES: [(&str, &str); 2] = [("en", "English"), ("vi", "Tiếng Việt")];

static VIETNAMESE: AtomicBool = AtomicBool::new(false);

pub fn set(code: &str) {
    VIETNAMESE.store(code == "vi", Relaxed);
}

/// Long texts have short keys, with their English version here.
const ENGLISH: [(&str, &str); 7] = [
    ("BROWSER_NOTE", "With the extension, downloads you start in a browser come here by themselves. Browsers only let you add an extension yourself, so this takes a minute, once."),
    ("CHROMIUM_STEPS", "1. Open chrome://extensions (Edge: edge://extensions) and turn on Developer mode.\n2. Press \"Load unpacked\" and choose the folder above."),
    ("FIREFOX_STEPS", "1. Open about:debugging, choose This Firefox, then Load Temporary Add-on.\n2. Pick manifest.json in the folder above. Firefox forgets it when it closes."),
    ("SPEED_NOTE", "The limit applies to each file separately. Turn it on or off under Downloads > Speed Limiter."),
    ("BATCH_NOTE", "Adds a group of files with numbered names, such as img001.jpg, img002.jpg and so on. Put an asterisk (*) where the number is."),
    (
        "HELP_QUEUES",
        "Downloads you leave for later go to the main download queue.\n\
         \"Start queue\" downloads its files a few at a time, in the order of the list.\n\
         \n\
         In the Scheduler you choose when each queue starts and stops, on which days, how many files it takes at the same time, and what happens when it is done.\n\
         \n\
         A synchronization queue checks finished files again and downloads only those that changed on the server.\n\
         \n\
         The program must be running for a schedule to work.",
    ),
    (
        "HELP_KEYS",
        "Ctrl+N  new download\n\
         Ctrl+V  add the links from the clipboard\n\
         Ctrl+A  select everything\n\
         Ctrl+F, F3  find, find next\n\
         Delete  remove from the list\n\
         Enter or double-click  open the progress or the properties\n\
         \n\
         Click a column title to sort, drag its edge to resize, right-click it to choose columns.\n\
         On a Mac, use Cmd instead of Ctrl.",
    ),
];

#[rustfmt::skip]
const VI: &[(&str, &str)] = &[
    ("SPEED_NOTE", "Giới hạn áp dụng riêng cho từng tệp. Bật hoặc tắt trong Tải xuống > Giới hạn tốc độ."),
    ("BATCH_NOTE", "Thêm một nhóm tệp có tên đánh số, ví dụ img001.jpg, img002.jpg… Đặt dấu sao (*) vào chỗ của con số."),
    ("HELP_QUEUES", "Tệp để tải sau sẽ nằm trong hàng đợi chính.\n\"Chạy hàng đợi\" tải lần lượt vài tệp một, theo thứ tự trong danh sách.\n\nTrong Lịch tải, bạn chọn giờ bắt đầu và giờ dừng, ngày trong tuần, số tệp tải cùng lúc và việc cần làm khi xong.\n\nHàng đợi đồng bộ kiểm tra lại các tệp đã xong và chỉ tải tệp nào thay đổi trên máy chủ.\n\nChương trình phải đang mở thì lịch mới chạy."),
    ("HELP_KEYS", "Ctrl+N  tải tệp mới\nCtrl+V  thêm liên kết từ bảng nhớ tạm\nCtrl+A  chọn tất cả\nCtrl+F, F3  tìm, tìm tiếp\nDelete  xoá khỏi danh sách\nEnter hoặc nhấp đúp  mở tiến trình hoặc thuộc tính\n\nNhấp vào tên cột để sắp xếp, kéo mép cột để đổi độ rộng, nhấp chuột phải để chọn cột.\nTrên máy Mac, dùng Cmd thay cho Ctrl."),

    // Browsers
    ("BROWSER_NOTE", "Khi có tiện ích, tệp bạn tải trong trình duyệt sẽ tự chuyển sang đây. Trình duyệt chỉ cho chính bạn thêm tiện ích, nên bạn cần làm một lần, mất khoảng một phút."),
    ("CHROMIUM_STEPS", "1. Mở chrome://extensions (Edge: edge://extensions) rồi bật Chế độ dành cho nhà phát triển.\n2. Bấm \"Tải tiện ích đã giải nén\" và chọn thư mục ở trên."),
    ("FIREFOX_STEPS", "1. Mở about:debugging, chọn Firefox này, rồi Tải tiện ích tạm thời.\n2. Chọn manifest.json trong thư mục ở trên. Firefox sẽ quên tiện ích khi đóng."),
    ("Browser integration", "Kết nối trình duyệt"),
    ("Folder", "Thư mục"),
    ("Copy", "Sao chép"),
    ("Copy the page address", "Sao chép địa chỉ trang"),
    ("The folder's address was copied", "Đã sao chép địa chỉ thư mục"),
    ("The page address was copied", "Đã sao chép địa chỉ trang"),
    ("Connected, last used {}", "Đã kết nối, dùng lần cuối {}"),
    ("Not connected yet", "Chưa kết nối"),

    // Video
    ("Catch video and FLV...", "Bắt video/FLV..."),
    ("Catch video and FLV", "Bắt video/FLV"),
    ("Start catching", "Bắt đầu bắt"),
    ("Stop catching", "Dừng bắt"),
    ("Not listening", "Chưa bật"),
    (
        "Set this address as the browser's proxy to keep the video it plays",
        "Đặt địa chỉ này làm proxy của trình duyệt để giữ lại video đang phát.",
    ),
    ("Nothing caught yet", "Chưa bắt được video nào"),
    ("Catching...", "Đang bắt…"),
    ("Whole", "Đủ"),
    ("Incomplete", "Thiếu"),
    ("Add to the list", "Thêm vào danh sách"),
    ("{} videos caught, {} https pages passed through", "Đã bắt {} video, {} trang https chỉ đi qua"),
    ("Listening on 127.0.0.1:{}", "Đang nghe 127.0.0.1:{}"),
    ("Catching is off", "Đã tắt bắt video"),
    ("The proxy address was copied", "Đã sao chép địa chỉ proxy"),

    // Menus and toolbar
    ("Tasks", "Tác vụ"),
    ("File", "Tệp"),
    ("Downloads", "Tải xuống"),
    ("View", "Xem"),
    ("Help", "Trợ giúp"),
    ("Add new download", "Thêm liên kết tải mới"),
    ("Add batch download", "Tải hàng loạt"),
    ("Add batch download from clipboard", "Tải hàng loạt từ bảng nhớ tạm"),
    ("Export", "Xuất"),
    ("Export to text file", "Xuất ra tệp văn bản"),
    ("Import", "Nhập"),
    ("Import from text file", "Nhập từ tệp văn bản"),
    ("Exit", "Thoát"),
    ("Stop All", "Dừng hết"),
    ("Delete all completed", "Xoá mọi tệp đã xong"),
    ("Find", "Tìm"),
    ("Find next", "Tìm tiếp"),
    ("Scheduler", "Lịch tải"),
    ("Start queue", "Chạy hàng đợi"),
    ("Stop queue", "Dừng hàng đợi"),
    ("Speed Limiter", "Giới hạn tốc độ"),
    ("Turn on", "Bật"),
    ("Turn off", "Tắt"),
    ("Settings...", "Cài đặt..."),
    ("Options", "Tuỳ chọn"),
    ("Show categories", "Hiện danh mục"),
    ("Hide categories", "Ẩn danh mục"),
    ("Arrange files", "Sắp xếp tệp"),
    ("By order of addition", "Theo thứ tự thêm vào"),
    ("Columns", "Cột"),
    ("Reset", "Đặt lại"),
    ("Toolbar", "Thanh công cụ"),
    ("Large buttons", "Nút lớn"),
    ("Small buttons", "Nút nhỏ"),
    ("Dark mode", "Nền tối"),
    ("Language", "Ngôn ngữ"),
    ("Scheduler and queues", "Lịch tải và hàng đợi"),
    ("Keyboard and mouse", "Bàn phím và chuột"),
    ("About", "Giới thiệu"),
    ("Open", "Mở"),
    ("Open folder", "Mở thư mục"),
    ("Resume download", "Tải tiếp"),
    ("Stop download", "Dừng tải"),
    ("Redownload", "Tải lại từ đầu"),
    ("Add to queue", "Thêm vào hàng đợi"),
    ("Delete from queue", "Bỏ khỏi hàng đợi"),
    ("Copy address", "Sao chép địa chỉ"),
    ("Remove", "Xoá"),
    ("Properties", "Thuộc tính"),
    ("Add URL", "Thêm URL"),
    ("Resume", "Tải tiếp"),
    ("Stop", "Dừng"),
    ("Delete", "Xoá"),
    ("Delete completed", "Xoá tệp xong"),

    // Main window
    ("Categories", "Danh mục"),
    ("All Downloads", "Tất cả"),
    ("Unfinished", "Chưa xong"),
    ("Finished", "Đã xong"),
    ("Queues", "Hàng đợi"),
    ("Main download queue", "Hàng đợi chính"),
    ("Synchronization queue", "Hàng đợi đồng bộ"),
    ("General", "Chung"),
    ("Compressed", "Tệp nén"),
    ("Documents", "Tài liệu"),
    ("Music", "Nhạc"),
    ("Programs", "Chương trình"),
    ("Video", "Video"),
    ("File Name", "Tên tệp"),
    ("Date Added", "Ngày thêm"),
    ("Q", "H"),
    ("Size", "Kích thước"),
    ("Status", "Trạng thái"),
    ("Time left", "Còn lại"),
    ("Transfer rate", "Tốc độ"),
    ("Last Try Date", "Lần tải gần nhất"),
    ("Description", "Mô tả"),
    ("Save To", "Lưu vào"),
    ("Referer", "Trang nguồn"),
    ("Complete", "Hoàn tất"),
    ("Error", "Lỗi"),
    ("Sample entry", "Mục mẫu"),
    ("Press \"Add URL\" or paste a link here to start a download", "Nhấn \"Thêm URL\" hoặc dán một liên kết vào đây để bắt đầu tải"),
    ("There are no downloads here", "Chưa có tệp nào ở đây"),
    ("{} downloads, {} in progress", "{} tệp, {} đang tải"),
    ("Total speed: {}", "Tổng tốc độ: {}"),
    ("Limit per file: {} KB/sec", "Giới hạn mỗi tệp: {} KB/giây"),
    ("There is no web address in the clipboard", "Bảng nhớ tạm không có địa chỉ web nào"),
    ("The list was saved to {}", "Đã lưu danh sách vào {}"),
    ("No web addresses were found in this file", "Không thấy địa chỉ web nào trong tệp này"),
    ("Nothing was found", "Không tìm thấy"),
    ("Queue started: {}", "Đã chạy: {}"),
    ("Queue finished: {}", "Đã tải xong: {}"),
    ("No files are waiting in this queue: {}", "Không có tệp nào đang chờ trong: {}"),
    ("{} files were added to the queue", "Đã thêm {} tệp vào hàng đợi"),
    ("{} sec", "{} giây"),
    ("{} KB/sec", "{} KB/giây"),
    ("{} MB/sec", "{} MB/giây"),
    ("{} GB/sec", "{} GB/giây"),
    ("{} Bytes/sec", "{} byte/giây"),
    ("{} min {} sec", "{} phút {} giây"),
    ("{} hour(s) {} min", "{} giờ {} phút"),

    // Common words
    ("OK", "OK"),
    ("Cancel", "Huỷ"),
    ("Close", "Đóng"),
    ("Apply", "Áp dụng"),
    ("Yes", "Có"),
    ("No", "Không"),
    ("New", "Mới"),
    ("Edit...", "Sửa..."),
    ("Browse...", "Chọn..."),
    ("Default", "Mặc định"),
    ("(unknown)", "(chưa rõ)"),
    ("Unknown size", "Chưa rõ cỡ"),
    ("Address", "Địa chỉ"),
    ("Login", "Đăng nhập"),
    ("Password", "Mật khẩu"),
    ("Category", "Danh mục"),
    ("{} files", "{} tệp"),
    ("{} ({} Bytes)", "{} ({} byte)"),

    // Adding
    ("Enter new address to download", "Nhập địa chỉ cần tải"),
    ("Use authorization", "Dùng đăng nhập"),
    ("Type an address that starts with http:// or https://", "Hãy nhập địa chỉ bắt đầu bằng http:// hoặc https://"),
    ("Download File Info", "Thông tin tệp tải"),
    ("Save As", "Lưu thành"),
    ("Remember this path for \"{}\" category", "Nhớ thư mục này cho danh mục \"{}\""),
    ("Asking...", "Đang hỏi..."),
    ("Can resume", "Tải tiếp được"),
    ("Can't resume", "Không tải tiếp"),
    ("Download Later", "Để tải sau"),
    ("Start Download", "Bắt đầu tải"),
    ("Duplicate download link", "Liên kết đã có"),
    ("This address is already in your download list. What would you like to do?", "Địa chỉ này đã có trong danh sách. Bạn muốn làm gì?"),
    ("Add it again with a numbered file name", "Thêm lần nữa, đánh số vào tên tệp"),
    ("Add it again and overwrite the existing file", "Thêm lần nữa và ghi đè tệp cũ"),
    ("Show it if it is complete, otherwise resume it", "Mở nếu đã xong, tải tiếp nếu chưa xong"),
    ("Remember my choice and don't ask again", "Nhớ lựa chọn này và không hỏi lại"),
    ("Batch download", "Tải hàng loạt"),
    ("Replace asterisk to", "Thay dấu sao bằng"),
    ("Numbers", "Số"),
    ("Letters", "Chữ cái"),
    ("From:", "Từ:"),
    ("To:", "Đến:"),
    ("Wildcard size", "Số chữ số"),
    ("First file:", "Tệp đầu:"),
    ("Second file:", "Tệp thứ hai:"),
    ("Last file:", "Tệp cuối:"),
    ("Choose the files to add to the main download queue:", "Chọn các tệp để thêm vào hàng đợi chính:"),
    ("Choose the files to download", "Chọn tệp để tải về"),
    ("Check all", "Chọn hết"),
    ("Clear all", "Bỏ chọn hết"),
    ("Grab a page", "Lấy tệp từ một trang web"),
    ("Grab a page...", "Lấy tệp từ một trang web..."),
    ("Load", "Đọc trang"),
    ("Reading the page...", "Đang đọc trang..."),
    ("{} files found on the page", "Tìm thấy {} tệp trên trang"),
    ("No files were found on this page", "Không tìm thấy tệp nào trên trang này"),
    ("Only files, not links", "Chỉ hiện tệp, không hiện liên kết"),

    // Progress
    ("Download status", "Tình trạng tải"),
    ("Options on completion", "Khi tải xong"),
    ("File size", "Kích thước tệp"),
    ("Downloaded", "Đã tải"),
    ("Resume capability", "Có thể tải tiếp"),
    ("Paused", "Đang tạm dừng"),
    ("Pause", "Tạm dừng"),
    ("Show details >>", "Xem chi tiết >>"),
    ("<< Hide details", "<< Ẩn chi tiết"),
    ("Start positions and download progress by connections", "Vị trí bắt đầu và tiến độ của từng kết nối"),
    ("N.", "Số"),
    ("Info", "Tình trạng"),
    ("Connecting...", "Đang kết nối..."),
    ("Send GET...", "Đang gửi yêu cầu..."),
    ("Receiving data...", "Đang nhận dữ liệu..."),
    ("Disconnect.", "Đã ngắt kết nối."),
    ("Use Speed Limiter", "Dùng giới hạn tốc độ"),
    ("Maximum download speed:", "Tốc độ tải tối đa:"),
    ("KBytes/sec", "KB/giây"),
    ("Remember these settings for this file after a stop", "Nhớ cài đặt này cho tệp sau khi dừng"),
    ("Save to: {}", "Lưu vào: {}"),
    ("Show download complete dialog", "Hiện thông báo khi tải xong"),
    ("Exit the program when done", "Thoát chương trình khi xong"),
    ("Turn off computer when done", "Tắt máy tính khi xong"),
    ("Turn off computer", "Tắt máy tính"),
    ("The computer turns off in {} seconds", "Máy tính sẽ tắt sau {} giây"),
    ("The program closes in {} seconds", "Chương trình sẽ đóng sau {} giây"),
    ("Now", "Ngay"),
    ("Speed Limiter settings", "Cài đặt giới hạn tốc độ"),
    ("Maximum download speed for one file", "Tốc độ tải tối đa của một tệp"),
    ("Always turn on Speed Limiter on startup", "Luôn bật giới hạn tốc độ khi mở chương trình"),

    // Finished, properties, deleting, finding
    ("Download complete", "Đã tải xong"),
    ("Downloaded {} ({} Bytes)", "Đã tải {} ({} byte)"),
    ("The file is saved as", "Tệp được lưu tại"),
    ("Don't show this dialog again", "Không hiện hộp thoại này nữa"),
    ("File Properties", "Thuộc tính tệp"),
    ("Unfinished, {}%", "Chưa xong, {}%"),
    ("For sites that ask where a link came from, or for a login:", "Cho trang web đòi biết trang nguồn hoặc đòi đăng nhập:"),
    ("The password is kept only until the program closes.", "Mật khẩu chỉ được giữ đến khi đóng chương trình."),
    ("Last try: {}", "Lần tải gần nhất: {}"),
    ("Confirm deletion of downloads", "Xác nhận xoá"),
    ("Are you sure you want to delete the selected downloads from the list?", "Bạn có chắc muốn xoá các mục đã chọn khỏi danh sách?"),
    ("Also delete finished files from the disk", "Xoá cả tệp đã tải xong trên đĩa"),
    ("The unfinished parts will be deleted from the disk.", "Phần đang tải dở sẽ bị xoá khỏi đĩa."),
    ("Remove all completed downloads from the list? The files stay on the disk.", "Xoá mọi mục đã xong khỏi danh sách? Các tệp vẫn còn trên đĩa."),
    ("Find file", "Tìm tệp"),
    ("File name or part of the name:", "Tên tệp hoặc một phần của tên:"),
    ("Description or part of the description:", "Mô tả hoặc một phần của mô tả:"),
    ("Match case", "Phân biệt chữ hoa, chữ thường"),
    ("Match whole string only", "Chỉ tìm khi khớp toàn bộ"),
    ("Version {}", "Phiên bản {}"),
    ("A download manager for Windows, macOS and Linux.", "Trình quản lý tải xuống cho Windows, macOS và Linux."),

    // Options
    ("File types", "Loại tệp"),
    ("Save to", "Nơi lưu"),
    ("Connection", "Kết nối"),
    ("Proxy", "Proxy"),
    ("Links", "Liên kết"),
    ("Automatically start downloading of URLs placed to clipboard", "Tự tải địa chỉ vừa được sao chép vào bảng nhớ tạm"),
    ("Only for the file types on the next tab.", "Chỉ với các loại tệp ở thẻ kế bên."),
    ("Appearance", "Giao diện"),
    ("Large toolbar buttons", "Nút lớn trên thanh công cụ"),
    ("Questions", "Hỏi lại"),
    ("Ask before deleting downloads from the list", "Hỏi trước khi xoá khỏi danh sách"),
    ("Automatically start downloading the following file types:", "Tự động tải các loại tệp sau:"),
    ("Used for links found in the clipboard. Separate the types by spaces; an asterisk stands for any characters.", "Dùng cho liên kết trong bảng nhớ tạm. Cách nhau bằng dấu cách; dấu sao thay cho ký tự bất kỳ."),
    ("Categories, file types, folders", "Danh mục, loại tệp, thư mục"),
    ("Automatically put in \"{}\" category the following file types:", "Tự đưa các loại tệp sau vào danh mục \"{}\":"),
    ("Everything that fits no other category", "Mọi tệp không thuộc danh mục nào khác"),
    ("Default download directory for \"{}\" category", "Thư mục lưu của danh mục \"{}\""),
    ("Delete category", "Xoá danh mục"),
    ("All categories", "Mọi danh mục"),
    ("Put every category's folder inside:", "Đặt thư mục của mọi danh mục bên trong:"),
    ("Set the file date as provided by the server", "Đặt ngày của tệp theo máy chủ"),
    ("Show Download File Info before a download starts", "Hiện thông tin tệp trước khi tải"),
    ("These settings don't relate to queue processing.", "Không áp dụng cho tệp tải theo hàng đợi."),
    ("If a duplicate download link is added:", "Khi thêm một liên kết đã có:"),
    ("Ask what to do", "Hỏi cách xử lý"),
    ("User-Agent for downloads:", "User-Agent dùng khi tải:"),
    ("Max. connections number", "Số kết nối tối đa"),
    ("Default max. conn. number", "Số kết nối tối đa mặc định"),
    ("Exceptions:", "Ngoại lệ:"),
    ("No exceptions", "Chưa có ngoại lệ"),
    ("Some servers allow only a few connections at once. Set a lower number for those servers here.", "Một số máy chủ chỉ cho vài kết nối cùng lúc. Hãy đặt số nhỏ hơn cho những máy chủ đó."),
    ("Restart a silent connection after", "Kết nối lại khi im lặng quá"),
    ("seconds", "giây"),
    ("Restarts before giving up", "Số lần kết nối lại trước khi báo lỗi"),
    ("Use a proxy server", "Dùng máy chủ proxy"),
    ("Start the address with http://, socks4:// or socks5://.", "Địa chỉ bắt đầu bằng http://, socks4:// hoặc socks5://."),
    ("Category name", "Tên danh mục"),
    ("File types of this category:", "Loại tệp của danh mục này:"),
    ("Only for files from the following sites:", "Chỉ với tệp từ các trang web sau:"),
    ("Separate sites by spaces. An asterisk stands for any characters.", "Cách nhau bằng dấu cách. Dấu sao thay cho ký tự bất kỳ."),
    ("Save future downloads of this category to:", "Lưu các tệp sau này của danh mục vào:"),
    ("This name is already in use.", "Tên này đã được dùng."),
    ("Max. connections number for a server", "Số kết nối tối đa cho một máy chủ"),
    ("Server", "Máy chủ"),
    ("You may use an asterisk as a wildcard.", "Có thể dùng dấu sao thay cho ký tự bất kỳ."),

    // Scheduler
    ("Schedule", "Lịch"),
    ("Files in the queue", "Tệp trong hàng đợi"),
    ("New queue", "Tạo mới"),
    ("Enter a name for the new queue", "Nhập tên cho hàng đợi mới"),
    ("Start now", "Chạy ngay"),
    ("The schedule was saved", "Đã lưu lịch tải"),
    ("One-time downloading", "Tải một lần"),
    ("Periodic synchronization", "Đồng bộ định kỳ"),
    ("Start download on program startup", "Bắt đầu tải khi mở chương trình"),
    ("Start download at", "Bắt đầu tải lúc"),
    ("Start again every", "Chạy lại sau mỗi"),
    ("hours", "giờ"),
    ("min", "phút"),
    ("Once at", "Một lần vào"),
    ("year-month-day", "năm-tháng-ngày"),
    ("Daily", "Hằng ngày"),
    ("Sunday", "Chủ nhật"),
    ("Monday", "Thứ hai"),
    ("Tuesday", "Thứ ba"),
    ("Wednesday", "Thứ tư"),
    ("Thursday", "Thứ năm"),
    ("Friday", "Thứ sáu"),
    ("Saturday", "Thứ bảy"),
    ("Stop download at", "Dừng tải lúc"),
    ("Number of retries for each file if downloading failed:", "Số lần thử lại mỗi tệp khi tải lỗi:"),
    ("Open the following file when done:", "Mở tệp sau khi xong:"),
    ("Download", "Tải"),
    ("files at the same time", "tệp cùng lúc"),
    ("This queue is empty", "Hàng đợi đang trống"),
    ("Move up", "Lên"),
    ("Move down", "Xuống"),

    // What can go wrong
    ("Cannot connect", "Không kết nối được"),
    ("The server asks for a login and password", "Máy chủ đòi tên đăng nhập và mật khẩu"),
    ("The server refused access to this file", "Máy chủ từ chối cho tải tệp này"),
    ("The file was not found on the server", "Không có tệp này trên máy chủ"),
    ("The server answered", "Máy chủ trả lời"),
    ("Cannot create the folder", "Không tạo được thư mục"),
    ("Cannot write to the folder", "Không ghi được vào thư mục"),
    ("Not enough space for the file", "Không đủ chỗ cho tệp"),
    ("The server sent a different file than before", "Máy chủ gửi một tệp khác với lần trước"),
    ("The connection was lost", "Mất kết nối"),
    ("The server closed the connection too early", "Máy chủ ngắt kết nối quá sớm"),
    ("Cannot write the file", "Không ghi được tệp"),
    ("The file is complete but can't be renamed", "Đã tải xong nhưng không đổi được tên tệp"),
    ("Stopped", "Đã dừng"),
];

fn look(table: &[(&str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|e| e.0 == key).map(|e| e.1)
}

/// The Vietnamese text of a key while Vietnamese is on.
pub fn find(key: &str) -> Option<&'static str> {
    if VIETNAMESE.load(Relaxed) { look(VI, key) } else { None }
}

pub fn t(key: &str) -> &str {
    find(key).or_else(|| look(&ENGLISH, key)).unwrap_or(key)
}

/// Like `t`, with each {} replaced in turn.
pub fn tf(key: &str, values: &[&dyn Display]) -> String {
    let mut out = String::new();
    let mut values = values.iter();
    for (n, part) in t(key).split("{}").enumerate() {
        if n > 0 {
            if let Some(v) = values.next() {
                out += &v.to_string();
            }
        }
        out += part;
    }
    out
}

/// Translates an error from the engine and keeps its technical end.
pub fn error(text: &str) -> String {
    if !VIETNAMESE.load(Relaxed) {
        return text.to_string();
    }
    let ends = text.match_indices([':', '(', ' ']).map(|(n, _)| n).chain([text.len()]);
    let best = ends.filter_map(|n| find(text[..n].trim_end()).map(|v| (n, v))).last();
    match best {
        Some((n, v)) if text[n..].starts_with('(') => format!("{v} {}", &text[n..]),
        Some((n, v)) => format!("{v}{}", &text[n..]),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every quoted text given to t() or tf() in the sources.
    fn keys(source: &str) -> Vec<String> {
        let mut out = Vec::new();
        for start in ["t(\"", "tf(\""] {
            for (at, _) in source.match_indices(start) {
                let before = source[..at].chars().last().unwrap_or(' ');
                if before.is_alphanumeric() || before == '_' || before == '.' {
                    continue;
                }
                let mut key = String::new();
                let mut chars = source[at + start.len()..].chars();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => key.extend(chars.next()),
                        '"' => break,
                        c => key.push(c),
                    }
                }
                out.push(key);
            }
        }
        out
    }

    #[test]
    fn everything_shown_has_a_translation() {
        let mut all: Vec<String> = [
            include_str!("app.rs"),
            include_str!("view.rs"),
            include_str!("dialogs.rs"),
            include_str!("model.rs"),
        ]
        .iter()
        .flat_map(|s| keys(s))
        .collect();
        assert!(all.len() > 150);
        all.extend(crate::model::default_columns().iter().map(|c| c.col.title().to_string()));
        all.extend(crate::model::default_queues().into_iter().map(|q| q.name));
        for name in ["All Downloads", "Unfinished", "Finished", "Delete completed", "Sunday", "Saturday", "First file:"] {
            all.push(name.into());
        }
        let missing: Vec<&String> = all.iter().filter(|k| look(VI, k).is_none()).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn translations_keep_their_places() {
        for (key, text) in VI {
            assert_eq!(key.matches("{}").count(), text.matches("{}").count(), "{key}");
        }
    }

    #[test]
    fn errors_keep_their_technical_end() {
        set("vi");
        let e = error("The file was not found on the server (404)");
        let c = error("Cannot connect: timed out");
        set("en");
        assert_eq!(e, "Không có tệp này trên máy chủ (404)");
        assert_eq!(c, "Không kết nối được: timed out");
        assert_eq!(tf("{} min {} sec", &[&2, &5]), "2 min 5 sec");
    }
}
