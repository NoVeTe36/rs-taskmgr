# Kiểm tra giao diện bằng tay

Phần máy không tự thử được, khoảng 20 phút. Ghi "đạt" hoặc điều bạn thấy khác.

1. **Gõ tiếng Việt.** Mở `rs-taskmgr.exe`, bấm Ctrl+F, gõ "tiến trình" bằng Telex rồi bằng VNI, với bộ gõ
   bạn hay dùng. Chữ phải đúng dấu, không lặp, không mất chữ. Sửa một dấu ở giữa từ cũng phải đúng.
2. **Narrator.** Bấm Ctrl+Win+Enter. Dùng Tab đi qua ô lọc, các nút và danh sách: Narrator đọc tên từng
   thứ. Trong danh sách, phím mũi tên đọc tên tiến trình và vị trí. Để yên 10 giây: Narrator không được
   đọc lại số liệu sau mỗi lần cập nhật. Bấm Ctrl+Win+Enter để tắt.
3. **Sáng và tối.** Đổi trong Settings > Personalization > Colors khi app đang mở. App phải đổi theo ngay,
   mọi chữ vẫn đọc rõ. Hàng trên cùng và quanh các ô biểu đồ phải pha nhẹ màu hình nền (Mica), không được đen
   kịt; tắt Transparency effects thì thành một màu.
   - Kéo hàng trên cùng để dời cửa sổ, nháy đúp vào nó để phóng to rồi khôi phục. Thử ba nút thu nhỏ, phóng to,
     đóng, và rê chuột lên nút phóng to: Windows 11 phải hiện bảng chia màn hình.
   - Kéo cửa sổ hẹp lại khi đang chọn một dòng: bảng bớt cột, tên tiến trình vẫn đọc được.
4. **Hai màn hình khác tỷ lệ.** Kéo cửa sổ qua lại. Chữ phải nét, cỡ chữ hợp với màn hình.
5. **So với Task Manager gốc.** Mở cả hai, so CPU và RAM toàn máy. CPU có thể lệch vài phần trăm: app này
   tính thời gian bận, bản gốc tính cả xung nhịp. Cột RAM của bản gốc là phần riêng, cột Working Set ở đây
   tính cả phần dùng chung, nên lớn hơn.
6. **Dòng đang chọn.** Chọn một tiến trình, sắp xếp theo CPU, đợi vài lần cập nhật. Dòng chọn vẫn là tiến
   trình đó, kể cả khi nó đổi chỗ.
7. **Dừng ứng dụng.** Chỉ thử với app không có dữ liệu quan trọng.
   - Mở Notepad, gõ vài chữ, chọn nó trong danh sách rồi bấm Delete. Notepad được yêu cầu đóng, có thể hỏi
     lưu (Notepad mới có thể tự giữ chữ và thoát luôn). Nếu nó hỏi, bấm Cancel: app phải báo nó chưa đóng và đưa nút Buộc dừng.
   - Mở một trình duyệt bạn không dùng tới, chọn dòng của cả app, bấm Shift+Delete. Hộp hỏi phải nêu đúng
     tên và số tiến trình. Đồng ý thì cả app biến mất.
   - Chuột phải vào Calculator, thử Tạm dừng, Chạy tiếp, Mức ưu tiên và Mở vị trí file. Trong danh sách,
     phím menu cũng mở được đúng menu đó.
   - Chọn dòng của cả nhóm svchost.exe, bấm Delete rồi Shift+Delete: lần nào app cũng chỉ báo chưa làm gì. Đừng
     thử với một svchost.exe riêng lẻ.
8. **Quyền quản trị.** Mở app như thường: Windows không hỏi gì. Mở Notepad bằng "Run as administrator", thử
   buộc dừng nó. App báo cần quyền và đưa nút có khiên "Mở lại với quyền Administrator".
   - Bấm nút, rồi bấm No ở hộp của Windows: app báo đã hủy và chạy tiếp, không có gì bị dừng.
   - Bấm ô CPU, bấm "Lấy quyền Administrator" ở thanh dưới cùng, bấm Yes: cửa sổ mới mở sẵn khung CPU,
     cửa sổ cũ tự đóng, thanh dưới cùng ghi "Có quyền Administrator".
   - Trong cửa sổ mới, buộc dừng Notepad đó: dừng được và Windows không hỏi thêm lần nào.
9. **Icon.** Icon phải giống Task Manager gốc, kể cả app từ Microsoft Store như Calculator. Cuộn nhanh:
   chữ và cột không nhảy khi icon hiện ra.
10. **Các ô trên đầu.** CPU, RAM, đĩa, mạng, GPU. Bấm một ô thì khung bên phải mở phần đó, có từng ổ đĩa và
    từng GPU; bấm lại thì đóng. Đường chạy từ phải sang trái. Thu nhỏ cửa sổ vài giây rồi mở lại, bấm Tạm dừng nửa phút rồi chạy tiếp: đường phải
    liền. Số đầu tiên sau đoạn dừng là mức trung bình của cả đoạn đó.
    - Mở trang Performance của Task Manager gốc bên cạnh: ổ đĩa phải cùng số và cùng chữ cái, GPU cùng tên.
      Mức dùng GPU, bộ nhớ và nhiệt độ gần bằng nhau; mở một video để thấy GPU tăng ở cả hai bên.
    - GPU cùng số thứ tự: GPU của CPU trước, card rời sau.
11. **Khởi động cùng Windows** (khoảng 5 phút). Bấm "Khởi động" ở hàng trên cùng, và mở trang Startup apps của
    Task Manager gốc cạnh nhau. App từ Microsoft Store chỉ có ở bản gốc.
    - Cùng một app phải cùng trạng thái Bật hoặc Tắt ở hai bên.
    - Chọn một app "Của bạn" không quan trọng, bấm Space để tắt. Mở lại trang Startup apps của bản gốc: nó
      phải là Disabled. Bật lại ở bản gốc, về app này bấm F5: phải thành Bật.
    - Chọn một app "Mọi người dùng" và tắt nó: app báo cần quyền Administrator, trạng thái giữ nguyên. Bấm nút
      có khiên, bấm Yes: app mở lại với khung này. Tắt lại: trạng thái đổi, Windows không hỏi thêm. Đổi lại như cũ
      khi xong.
    - Để một app ở Tắt, đăng xuất rồi đăng nhập lại: app đó không tự chạy. Bật lại nếu bạn cần nó.
