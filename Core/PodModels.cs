namespace PodPeek.Core;

public enum PodKind
{
    /// <summary>Tai nhét trong, có hộp sạc (AirPods, AirPods Pro, Beats Fit Pro...).</summary>
    Earbuds,
    /// <summary>Tai chụp hoặc tai không có hộp: chỉ có một mức pin.</summary>
    Headphones,
}

/// <summary>Mẫu tai nghe, nhận ra từ mã mẫu trong gói Bluetooth LE.</summary>
public sealed record PodModel(ushort Id, string Name, PodKind Kind)
{
    public bool HasCase => Kind == PodKind.Earbuds;

    // Mã mẫu lấy từ các dự án mã nguồn mở (OpenPods, AirPodsDesktop, LibrePods).
    // Mẫu nào ghi "chưa kiểm chứng" thì khi có máy thật hãy xem log của --scan và sửa lại nếu sai.
    static readonly Dictionary<ushort, PodModel> Known = new PodModel[]
    {
        new(0x2002, "AirPods", PodKind.Earbuds),
        new(0x200F, "AirPods (thế hệ 2)", PodKind.Earbuds),
        new(0x2013, "AirPods (thế hệ 3)", PodKind.Earbuds),
        new(0x2019, "AirPods 4", PodKind.Earbuds),                 // chưa kiểm chứng
        new(0x201B, "AirPods 4 (chống ồn)", PodKind.Earbuds),      // chưa kiểm chứng
        new(0x200E, "AirPods Pro", PodKind.Earbuds),
        new(0x2014, "AirPods Pro 2", PodKind.Earbuds),
        new(0x2024, "AirPods Pro 2 (USB-C)", PodKind.Earbuds),
        new(0x200A, "AirPods Max", PodKind.Headphones),
        new(0x201F, "AirPods Max (USB-C)", PodKind.Headphones),    // chưa kiểm chứng
        new(0x200B, "Powerbeats Pro", PodKind.Earbuds),
        new(0x2011, "Beats Studio Buds", PodKind.Earbuds),
        new(0x2012, "Beats Fit Pro", PodKind.Earbuds),
        new(0x2016, "Beats Studio Buds+", PodKind.Earbuds),        // chưa kiểm chứng
        new(0x2003, "Powerbeats3", PodKind.Headphones),
        new(0x2005, "BeatsX", PodKind.Headphones),
        new(0x2006, "Beats Solo3", PodKind.Headphones),
        new(0x2009, "Beats Studio3", PodKind.Headphones),
        new(0x200C, "Beats Solo Pro", PodKind.Headphones),
        new(0x2010, "Beats Flex", PodKind.Headphones),
    }.ToDictionary(m => m.Id);

    /// <summary>Mẫu chưa có trong danh sách (ví dụ 0x2036 gặp ở một bộ AirPods thật) vẫn coi là tai nhét có hộp, tên chung "AirPods".</summary>
    public static PodModel FromId(ushort id) =>
        Known.TryGetValue(id, out var model) ? model : new PodModel(id, "AirPods", PodKind.Earbuds);
}
