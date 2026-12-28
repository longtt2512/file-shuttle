//! The UI, native menus and background tasks share one process-wide language.
//! Pair each translation with its key so a missing translation is a build error.
use serde::{Deserialize, Serialize};
use std::{
    fmt::Display,
    sync::atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum Language {
    #[serde(rename = "en")]
    English,
    #[default]
    #[serde(rename = "vi", other)]
    Vietnamese,
}

static CURRENT: AtomicU8 = AtomicU8::new(Language::Vietnamese as u8);

impl Language {
    pub fn activate(self) {
        CURRENT.store(self as u8, Ordering::Relaxed);
    }

    fn current() -> Self {
        if CURRENT.load(Ordering::Relaxed) == Self::English as u8 {
            Self::English
        } else {
            Self::Vietnamese
        }
    }
}

macro_rules! labels {
    ($($name:ident: $vi:literal, $en:literal;)+) => {
        $(pub fn $name() -> &'static str {
            match Language::current() {
                Language::Vietnamese => $vi,
                Language::English => $en,
            }
        })+
    };
}

macro_rules! messages {
    ($($name:ident($($arg:ident),+): $vi:literal, $en:literal;)+) => {
        $(pub fn $name($($arg: impl Display),+) -> String {
            match Language::current() {
                Language::Vietnamese => format!($vi),
                Language::English => format!($en),
            }
        })+
    };
}

labels! {
    // App, menus and settings
    devices: "Thiết bị", "Devices";
    files: "Duyệt tệp", "Browse Files";
    add_device: "Thêm thiết bị", "Add Device";
    add_device_menu: "Thêm thiết bị…", "Add Device…";
    settings: "Cài đặt", "Settings";
    settings_menu: "Cài đặt…", "Settings…";
    all_settings: "Tất cả cài đặt…", "All Settings…";
    activity: "Nhật ký hoạt động", "Activity";
    no_activity: "Chưa có hoạt động.", "No activity yet.";
    about: "Giới thiệu File Shuttle", "About File Shuttle";
    hide_app: "Ẩn File Shuttle", "Hide File Shuttle";
    hide_others: "Ẩn ứng dụng khác", "Hide Others";
    show_all: "Hiện tất cả", "Show All";
    quit: "Thoát File Shuttle", "Quit File Shuttle";
    refresh: "Làm mới", "Refresh";
    close_window: "Đóng cửa sổ", "Close Window";
    window: "Cửa sổ", "Window";
    minimize: "Thu nhỏ", "Minimize";
    zoom: "Thu phóng", "Zoom";
    language: "Ngôn ngữ", "Language";
    appearance: "Giao diện", "Appearance";
    system: "Hệ thống", "System";
    light: "Sáng", "Light";
    dark: "Tối", "Dark";
    devices_finder: "Thiết bị và Finder", "Devices and Finder";
    auto_mount: "Tự động gắn ổ", "Mount Automatically";
    auto_mount_info: "Tự động gắn ổ khi kết nối", "Mount automatically when connected";
    auto_mount_settings:
        "Tự động gắn ổ khi kết nối hoặc mở ứng dụng",
        "Mount on connection or app launch";
    hidden_settings: "Hiện tệp ẩn trong trình duyệt", "Show hidden files in the browser";
    keep_running:
        "Tiếp tục chạy trên thanh menu khi đóng cửa sổ",
        "Keep running in the menu bar when the window closes";
    connection_guide: "Hướng dẫn kết nối Android", "Android connection guide";
    quit_busy:
        "Đợi thao tác hiện tại hoàn tất hoặc hủy truyền tệp trước khi thoát.",
        "Wait for the current operation to finish or cancel the transfer before quitting.";

    // Devices
    no_devices: "Chưa có thiết bị", "No devices";
    scanning: "Đang tìm thiết bị…", "Looking for devices…";
    device_info: "Thông tin thiết bị", "Device Info";
    refresh_devices: "Làm mới thiết bị", "Refresh devices";
    disconnect_hint: "Ngắt kết nối Wi-Fi sau khi tháo ổ", "Disconnect Wi-Fi after ejecting the drive";
    disconnect_wifi: "Ngắt kết nối Wi-Fi", "Disconnect Wi-Fi";
    device_name: "Tên thiết bị", "Device name";
    serial_number: "Số sê-ri", "Serial number";
    drive: "Ổ đĩa", "Drive";
    internal_storage: "Bộ nhớ trong", "Internal storage";
    mtp_storage: "Bộ nhớ MTP", "MTP storage";
    mtp_device: "Thiết bị MTP", "MTP device";
    eject_first: "Tháo ổ trước khi chuyển bộ nhớ", "Eject the drive before switching storage";
    read_only: "Chỉ đọc", "Read-only";
    no_capacity: "Chưa đọc được dung lượng", "Capacity unavailable";
    unavailable: "Chưa truy cập được", "Unavailable";
    status: "Trạng thái", "Status";
    emulator: "Trình giả lập · ADB", "Emulator · ADB";
    allow_debugging:
        "Mở khóa Android và chọn Cho phép gỡ lỗi USB trên thiết bị.",
        "Unlock Android and allow USB debugging on the device.";
    check_link:
        "Kiểm tra cáp hoặc Wi-Fi và mở khóa thiết bị.",
        "Check your cable or Wi-Fi and unlock your device.";
    retry: "Thử lại", "Try Again";
    switch_mtp: "Chuyển sang MTP", "Switch to MTP";
    switch_adb: "Chuyển sang ADB", "Switch to ADB";
    mount: "Gắn ổ đĩa", "Mount Drive";
    eject: "Tháo ổ đĩa", "Eject Drive";
    finder: "Hiện trong Finder", "Show in Finder";
    open_in_finder: "Gắn ổ nếu cần và mở trong Finder", "Mount if needed and open in Finder";
    ejecting: "Đang tháo ổ…", "Ejecting…";
    mounting: "Đang gắn ổ…", "Mounting…";
    mounted: "Đã gắn ổ", "Mounted";
    needs_attention: "Cần kiểm tra", "Check device";
    offline: "Ngoại tuyến", "Offline";
    unauthorized: "Chờ cấp quyền", "Allow access";
    connecting: "Đang kết nối…", "Connecting…";
    connected: "Đã kết nối", "Connected";
    device_timeout:
        "Thiết bị không phản hồi. Mở khóa và thử lại.",
        "The device is not responding. Unlock it and try again.";
    device_not_ready: "Thiết bị chưa sẵn sàng", "The device is not ready";
    select_device:
        "Chọn thiết bị đã kết nối trước khi truyền tệp.",
        "Select a connected device before transferring files.";
    no_android: "Chưa kết nối Android", "No Android device connected";
    device_disconnected: "Thiết bị đã ngắt kết nối", "Device disconnected";
    connect_prompt: "Kết nối bằng cáp USB hoặc Wi-Fi.", "Connect via USB or Wi-Fi.";
    view_devices: "Xem thiết bị", "View Devices";

    // Connection assistant
    connect_android: "Kết nối Android", "Connect Android";
    choose_link: "Chọn cách kết nối với máy Mac.", "Choose how to connect to your Mac.";
    mtp_summary:
        "Cắm cáp và chọn Truyền tệp trên Android.",
        "Connect the cable and select File Transfer on Android.";
    adb_summary: "Dành cho Android đã bật gỡ lỗi USB.", "For Android devices with USB debugging enabled.";
    wifi_summary:
        "Ghép đôi bằng mã QR, mã 6 chữ số hoặc IP.",
        "Use a QR code, a six-digit code or an IP address.";
    browse_mac: "Duyệt tệp trên Mac", "Browse Mac Files";
    rescan: "Tìm lại thiết bị", "Scan Again";
    connect_mtp: "Kết nối USB bằng MTP", "Connect via USB using MTP";
    connect_adb: "Kết nối USB bằng ADB", "Connect via USB using ADB";
    unlock: "Mở khóa thiết bị", "Unlock your device";
    unlock_help:
        "Dùng cáp USB hỗ trợ truyền dữ liệu để kết nối Android với Mac.",
        "Connect Android to your Mac with a USB data cable.";
    choose_transfer: "Chọn Truyền tệp", "Select File Transfer";
    transfer_help:
        "Chạm vào thông báo USB trên Android rồi chọn Truyền tệp hoặc MTP.",
        "Tap the USB notification on Android and select File Transfer or MTP.";
    mount_help:
        "Chọn thiết bị bên trái và bấm Gắn ổ đĩa. Nếu MTP đang bận, đóng ứng dụng Ảnh hoặc Trình lấy ảnh.",
        "Choose the device on the left and click Mount Drive. If MTP is busy, close Photos or Image Capture.";
    developer_options: "Bật tùy chọn nhà phát triển", "Enable developer options";
    developer_help:
        "Trong Cài đặt của Android, mở Giới thiệu thiết bị và chạm 7 lần vào Số bản dựng.",
        "In Android Settings, open About device and tap Build number seven times.";
    usb_debugging: "Bật gỡ lỗi USB", "Enable USB debugging";
    usb_debugging_help:
        "Mở Tùy chọn nhà phát triển, bật Gỡ lỗi USB rồi kết nối Android với Mac bằng cáp dữ liệu.",
        "In Developer options, enable USB debugging and connect Android to the Mac with a data cable.";
    authorize_android: "Cho phép trên Android", "Authorize this Mac on Android";
    authorize_help:
        "Mở khóa thiết bị và xác nhận Cho phép gỡ lỗi USB. Chọn thiết bị trong danh sách bên trái.",
        "Unlock Android and allow USB debugging. Select your device on the left.";
    find_devices: "Tìm thiết bị", "Find Devices";
    connect_wifi: "Kết nối qua Wi-Fi", "Connect via Wi-Fi";
    qr_code: "Mã QR", "QR Code";
    pairing_code: "Mã ghép đôi", "Pairing Code";
    ip_address: "Địa chỉ IP", "IP Address";
    qr_help:
        "Trên Android 11 trở lên, mở Tùy chọn nhà phát triển → Gỡ lỗi không dây → Ghép đôi bằng mã QR. Quét mã khi cả hai máy dùng cùng Wi-Fi.",
        "On Android 11 or later, open Developer options → Wireless debugging → Pair device with QR code. Scan the code while both devices are on the same Wi-Fi network.";
    code_help:
        "Trong Gỡ lỗi không dây, chọn Ghép đôi bằng mã ghép đôi. Nhập địa chỉ kèm cổng ghép đôi và mã 6 chữ số đang hiện trên Android.",
        "In Wireless debugging, choose Pair device with pairing code. Enter the address, pairing port and six-digit code shown on Android.";
    address_help:
        "Nhập IP và cổng trên màn hình Gỡ lỗi không dây của thiết bị đã ghép đôi. Với ADB qua TCP, cổng mặc định là 5555.",
        "Enter the IP address and port shown in Wireless debugging on your paired device. ADB over TCP uses port 5555 by default.";
    pair_address: "Địa chỉ và cổng ghép đôi", "Pairing address and port";
    connect_address: "Địa chỉ và cổng kết nối", "Connection address and port";
    discovered: "Đã tìm thấy", "Nearby devices";
    pair: "Ghép đôi", "Pair";
    connect: "Kết nối", "Connect";
    new_qr: "Tạo mã QR mới", "Generate a new QR code";
    invalid_code: "Nhập mã ghép đôi gồm 6 chữ số.", "Enter a six-digit pairing code.";
    missing_port: "Cần nhập cả cổng ghép đôi", "Include the pairing port";
    enter_ip:
        "Nhập IP và cổng, ví dụ 192.168.1.12:37125",
        "Enter an IP address and port, e.g. 192.168.1.12:37125";
    invalid_address: "Địa chỉ thiết bị không hợp lệ", "Invalid device address";
    pair_failed:
        "Ghép đôi thất bại. Kiểm tra mã và cổng ghép đôi.",
        "Pairing failed. Check the code and pairing port.";
    paired:
        "Đã ghép đôi. Nếu thiết bị chưa hiện, nhập cổng kết nối ở thẻ Địa chỉ IP.",
        "Paired. If your device does not appear, enter the connection port in the IP Address tab.";
    no_wifi_device: "Chưa chọn thiết bị Wi-Fi", "Select a Wi-Fi device first";
    wifi_disconnected: "Đã ngắt kết nối Wi-Fi", "Wi-Fi disconnected";

    // File browser and dialogs
    mac: "Máy Mac", "Mac";
    back: "Quay lại", "Back";
    forward: "Tiến tới", "Forward";
    up: "Thư mục cha", "Enclosing folder";
    search: "Tìm kiếm", "Search";
    clear_search: "Xóa tìm kiếm", "Clear search";
    refresh_folder: "Làm mới thư mục", "Refresh folder";
    home: "Thư mục nhà", "Home";
    downloads: "Tải về", "Downloads";
    desktop: "Màn hình nền", "Desktop";
    documents: "Tài liệu", "Documents";
    pictures: "Hình ảnh", "Pictures";
    music: "Nhạc", "Music";
    movies: "Phim", "Movies";
    storage: "Bộ nhớ", "Storage";
    camera: "Máy ảnh", "Camera";
    copy_path: "Sao chép đường dẫn", "Copy Path";
    folder_in_finder: "Mở thư mục trong Finder", "Open folder in Finder";
    name: "Tên", "Name";
    size: "Cỡ", "Size";
    modified: "Ngày sửa", "Modified";
    open: "Mở", "Open";
    new_folder: "Thư mục mới", "New Folder";
    rename_menu: "Đổi tên…", "Rename…";
    trash_menu: "Chuyển vào Thùng rác…", "Move to Trash…";
    delete_menu: "Xóa khỏi Android…", "Delete from Android…";
    delete_hint: "Xóa mục đã chọn (⌘⌫)", "Delete selection (⌘⌫)";
    rename_hint: "Đổi tên (Return)", "Rename (Return)";
    new_folder_hint: "Thư mục mới (⇧⌘N)", "New folder (⇧⌘N)";
    reading: "Đang đọc thư mục…", "Loading folder…";
    cannot_open_folder: "Không mở được thư mục", "Could not open folder";
    go_to_root: "Về thư mục gốc", "Go to root folder";
    no_results: "Không có kết quả", "No results";
    empty_folder: "Thư mục trống", "Empty folder";
    hide_hidden: "Ẩn tệp hệ thống", "Hide hidden files";
    show_hidden: "Hiện tệp ẩn", "Show Hidden Files";
    cannot_complete: "Không thể hoàn tất thao tác", "Could not complete the operation";
    close: "Đóng", "Close";
    copy_error: "Sao chép lỗi", "Copy Error";
    rename: "Đổi tên", "Rename";
    enter_name: "Nhập tên", "Enter a name";
    name_taken: "Tên này đã tồn tại", "This name is already in use";
    create: "Tạo", "Create";
    cancel: "Hủy", "Cancel";
    confirm_trash: "Chuyển vào Thùng rác?", "Move to Trash?";
    confirm_delete: "Xóa vĩnh viễn khỏi Android?", "Permanently delete from Android?";
    delete_warning:
        "Tệp và mọi nội dung trong thư mục đã chọn sẽ bị xóa. Bạn không thể hoàn tác thao tác này.",
        "All selected files and folder contents will be deleted. This action cannot be undone.";
    trash: "Chuyển vào Thùng rác", "Move to Trash";
    delete_permanently: "Xóa vĩnh viễn", "Delete Permanently";
    creating: "Đang tạo thư mục", "Creating folder";
    renaming: "Đang đổi tên", "Renaming";
    deleting: "Đang xóa", "Deleting";

    // Transfers, storage and diagnostics
    send: "Gửi lên Android", "Send to Android";
    receive: "Lấy về Mac", "Copy to Mac";
    drop_android: "Thả để chép lên Android", "Drop to copy to Android";
    drop_mac: "Thả để chép về Mac", "Drop to copy to Mac";
    cancelling: "Đang hủy và dọn tệp tạm…", "Cancelling and cleaning up…";
    calculating: "Đang tính dung lượng…", "Calculating size…";
    transfer_cancelled: "Đã hủy truyền tệp", "Transfer cancelled";
    empty_selection: "Chưa chọn tệp", "No files selected";
    invalid_destination: "Thư mục đích không hợp lệ", "Invalid destination folder";
    destination_busy:
        "Chờ thư mục đích tải xong hoặc chọn một thư mục khác.",
        "Wait for the destination to load or choose a different folder.";
    out_of_space: "Android không đủ chỗ trống", "Not enough space on Android";
    batch_too_large: "Tổng dung lượng tệp quá lớn", "The selected files are too large to transfer together";
    missing_adb:
        "Không mở được adb. Kiểm tra Android SDK Platform-Tools",
        "Could not start adb. Check Android SDK Platform-Tools";
    missing_input: "Thiếu đầu vào ADB", "ADB input unavailable";
    missing_output: "Thiếu đầu ra ADB", "ADB output unavailable";
    adb_ended: "Tiến trình ADB đã kết thúc", "The ADB process has ended";
    adb_timeout:
        "ADB không phản hồi. Hãy kiểm tra kết nối",
        "ADB is not responding. Check your connection";
    null_path: "Đường dẫn chứa ký tự rỗng", "The path contains a null character";
    capacity_error: "Không đọc được dung lượng", "Cannot read storage capacity";
    missing_type: "Thiếu loại tệp", "Missing file type";
    missing_size: "Thiếu kích thước", "Missing file size";
    missing_date: "Thiếu ngày sửa đổi", "Missing modification date";
    missing_name: "Thiếu tên tệp", "Missing file name";
    missing_permissions: "Thiếu quyền truy cập", "Missing permissions";
    bad_listing: "Không đọc được danh sách tệp Android", "Cannot read the Android file list";
    confirmation_timeout:
        "Hết thời gian chờ thiết bị xác nhận",
        "Timed out waiting for the device to confirm the operation";
    invalid_utf8: "Tên tệp không phải UTF-8", "File name is not valid UTF-8";
    invalid_name: "Tên tệp không hợp lệ", "Invalid file name";
    name_required: "Cần nhập tên hợp lệ", "Enter a valid name";
    invalid_characters:
        "Tên không được chứa dấu / hoặc ký tự rỗng",
        "Names cannot contain a slash or null character";
    name_too_long: "Tên dài quá 255 byte", "Name exceeds 255 bytes";
    mtp_port: "Không tìm thấy cổng MTP", "MTP port not found";
    mtp_timeout: "Thiết bị MTP không phản hồi", "The MTP device is not responding";
    mtp_scan_timeout: "MTP không phản hồi", "MTP is not responding";
    mtp_busy:
        "MTP đang được ứng dụng khác sử dụng. Đóng Ảnh hoặc Trình lấy ảnh, cắm lại cáp rồi thử lại.",
        "Another app is using MTP. Close Photos or Image Capture, reconnect the cable and try again.";
    mtp_unlock:
        "Hãy mở khóa thiết bị và chọn Truyền tệp trên màn hình USB.",
        "Unlock your device and select File Transfer in USB settings.";
    mtp_invalid_name: "Tên MTP không hợp lệ", "Invalid MTP name";
    mtp_missing: "Không tìm thấy mục MTP", "MTP item not found";
    cannot_change_root: "Không thể thay đổi thư mục gốc", "Cannot change the root folder";
    not_folder: "Đường dẫn không phải thư mục", "The path is not a folder";
    missing_parent: "Thiếu thư mục cha", "Missing parent folder";
    exists: "Tên đã tồn tại", "File exists";
    item_changed: "Loại mục đã thay đổi", "The item type has changed";
    folder_not_empty: "Thư mục còn tệp", "Folder is not empty";
    mtp_rename: "Với MTP, hãy đổi tên và di chuyển riêng.", "With MTP, rename and move items separately.";
    mtp_size: "Kích thước tệp MTP chưa khớp", "MTP file size mismatch";
    mtp_capacity_timeout: "Hết thời gian chờ dung lượng MTP", "Timed out reading MTP storage capacity";
    outside_storage: "Đường dẫn nằm ngoài bộ nhớ đã chọn", "Path is outside the selected storage";
    storage_read_only: "Bộ nhớ chỉ cho phép đọc", "Storage is read-only";
    listing_timeout: "Hết thời gian chờ danh sách tệp", "Timed out reading the file list";
    recursive_move: "Không thể di chuyển thư mục vào chính nó", "Cannot move a folder into itself";
    invalid_position: "Vị trí đọc không hợp lệ", "Invalid read position";
    source_changed: "Tệp nguồn đã thay đổi", "The source file has changed";
    write_timeout: "Hết thời gian chờ ghi tệp", "Timed out writing the file";
    upload_size: "Kích thước tệp không khớp sau khi gửi", "File size mismatch after upload";
    read_timeout: "Hết thời gian chờ đọc tệp từ Android", "Timed out reading from Android";
    finder_timeout: "Finder mất quá lâu để gắn ổ đĩa", "Timed out mounting the drive in Finder";
    finder_unmounted: "macOS chưa gắn ổ đĩa", "macOS did not mount the drive";
    eject_timeout: "Finder chưa phản hồi khi tháo ổ", "Timed out ejecting the drive in Finder";

    // Preview
    preview: "Xem trước", "Preview";
    preview_hint: "Phóng to bản xem trước (phím cách)", "Expand preview (Space)";
    expand_preview: "Phóng to", "Expand";
    quick_look: "Xem nhanh", "Quick Look";
    previous_file: "Tệp trước (←)", "Previous file (←)";
    next_file: "Tệp tiếp theo (→)", "Next file (→)";
    close_preview: "Đóng bản xem trước (Esc)", "Close preview (Esc)";
    back_to_list: "Trở về danh sách (Esc)", "Back to file list (Esc)";
    copy_text: "Sao chép văn bản", "Copy Text";
    copied: "Đã sao chép", "Copied";
    preparing: "Đang tải bản xem trước…", "Loading preview…";
    preview_failed: "Không thể xem trước tệp", "Preview unavailable";
    preview_empty: "Tệp trống", "Empty file";
    preview_unsupported:
        "Định dạng này chưa hỗ trợ xem trước trong ứng dụng.",
        "This file type cannot be previewed in the app.";
    preview_large:
        "Tệp này quá lớn để tải tạm. Dùng Xem nhanh để xem qua Finder.",
        "This file is too large to cache. Use Quick Look to view it via Finder.";
    preview_timeout: "Hết thời gian chờ bản xem trước. Hãy thử lại.", "Preview timed out. Try again.";
    preview_media_error:
        "macOS không phát được tệp này. Hãy kiểm tra định dạng hoặc kết nối.",
        "macOS could not play this file. Check the format or connection.";
    preview_invalid:
        "macOS không đọc được tệp. Tệp có thể bị hỏng hoặc sai định dạng.",
        "macOS could not read this file. It may be damaged or in an unsupported format.";
    preview_view_error: "Không tạo được khung xem trước.", "Could not create the preview view.";
    preview_file_only: "Chọn một tệp thông thường để xem trước.", "Select a regular file to preview.";
    image: "Ảnh", "Image";
    audio: "Âm thanh", "Audio";
    text: "Văn bản", "Text";
    document: "Tài liệu văn phòng", "Office document";
    generic_file: "Tệp", "File";
}

messages! {
    menu_error(error): "Thanh menu: {error}", "Menu bar: {error}";
    save_error(error): "Không lưu được tùy chọn: {error}", "Could not save preferences: {error}";
    ejected_finder(name): "Đã tháo {name} trong Finder", "Ejected {name} in Finder";
    disconnected(name): "Đã ngắt {name}", "Disconnected {name}";
    mounted_finder(name): "Đã gắn {name} vào Finder", "Mounted {name} in Finder";
    ejected(name): "Đã tháo {name}", "Ejected {name}";
    storage_usage(used, total, free):
        "Đã dùng {used} / {total} · Còn trống {free}",
        "{used} of {total} used · {free} free";
    sd_card(path): "Thẻ SD · {path}", "SD card · {path}";
    pair_error(response): "Kết nối Wi-Fi thất bại. {response}", "Wi-Fi connection failed. {response}";
    wifi_connected(endpoint): "Đã kết nối {endpoint} qua Wi-Fi", "Connected to {endpoint} via Wi-Fi";
    disconnect_error(response): "Không thể ngắt kết nối. {response}", "Could not disconnect. {response}";
    mount_error(status, error):
        "Không thể gắn ổ trong Finder ({status}). {error}",
        "Could not mount the drive in Finder ({status}). {error}";
    eject_error(error):
        "Đóng các tệp đang mở trên ổ rồi thử lại. {error}",
        "Close open files on the drive and try again. {error}";
    backup_left(name): "Bản cũ còn ở {name}", "Previous version saved as {name}";
    cannot_read(path): "Không đọc được {path}", "Cannot read {path}";
    copy_to(path): "Chép vào {path}", "Copy to {path}";
    created(name): "Đã tạo “{name}”", "Created “{name}”";
    renamed(name): "Đã đổi tên thành “{name}”", "Renamed to “{name}”";
    delete_failed(done, total, name):
        "Đã xử lý {done}/{total} mục. Lỗi khi xóa “{name}”",
        "Processed {done}/{total} items. Could not delete “{name}”";
    trashed(items): "Đã chuyển {items} vào Thùng rác", "Moved {items} to Trash";
    removed(items): "Đã xóa {items} khỏi Android", "Deleted {items} from Android";
    items_on(items, target): "{items} trên {target}", "{items} on {target}";
    download_size(read, size):
        "Kích thước tệp tải về không khớp ({read}/{size} byte)",
        "Download size mismatch ({read}/{size} bytes)";
    special_file(path):
        "Không sao chép liên kết hoặc tệp đặc biệt: {path}",
        "Cannot copy links or special files: {path}";
    copy_failed(done, total, name):
        "Đã chép {done}/{total} mục. Lỗi ở “{name}”",
        "Copied {done}/{total} items. Failed at “{name}”";
    sent(items, size): "Đã chép {items} lên Android · {size}", "Copied {items} to Android · {size}";
    received(items, size): "Đã chép {items} về Mac · {size}", "Copied {items} to Mac · {size}";
    kept_both(count):
        "Đã giữ cả hai bản cho {count} mục trùng tên",
        "Kept both copies for {count} matching names";
    cleanup_failed(path, error):
        "Không dọn được thư mục tạm {path}: {error}",
        "Could not remove temporary folder {path}: {error}";
    text_limit(size): "Chỉ hiển thị {size} đầu tiên", "Showing the first {size}";
}

pub fn items(count: usize) -> String {
    match Language::current() {
        Language::Vietnamese => format!("{count} mục"),
        Language::English if count == 1 => "1 item".into(),
        Language::English => format!("{count} items"),
    }
}

pub fn selected(count: usize) -> String {
    match Language::current() {
        Language::Vietnamese => format!("Đã chọn {count} mục"),
        Language::English => format!("{} selected", items(count)),
    }
}

pub fn results(count: usize) -> String {
    match Language::current() {
        Language::Vietnamese => format!("{count} kết quả"),
        Language::English if count == 1 => "1 result".into(),
        Language::English => format!("{count} results"),
    }
}
