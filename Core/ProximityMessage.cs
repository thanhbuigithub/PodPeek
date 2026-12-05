namespace PodPeek.Core;

/// <summary>Trạng thái AirPods đọc được từ một gói Bluetooth LE.</summary>
public sealed record PodStatus
{
    public required PodModel Model { get; init; }

    /// <summary>Pin theo %, bước 10%. null = không có số (tai không kết nối với hộp, hoặc không có).</summary>
    public int? Left { get; init; }
    public int? Right { get; init; }
    public int? Case { get; init; }
    /// <summary>Pin của tai chụp (AirPods Max, Beats Solo...).</summary>
    public int? Single { get; init; }

    public bool LeftCharging { get; init; }
    public bool RightCharging { get; init; }
    public bool CaseCharging { get; init; }

    public bool LeftInEar { get; init; }
    public bool RightInEar { get; init; }
    public bool BothInCase { get; init; }
    /// <summary>Ít nhất một tai đang nằm trong hộp. Bit nắp hộp chỉ có nghĩa khi điều này đúng.</summary>
    public bool AnyInCase { get; init; }
    /// <summary>Bit nắp hộp thô. Khi cả hai tai ở ngoài hộp, bit này không phản ánh nắp thật: dùng <see cref="CaseLidOpen"/>.</summary>
    public bool LidOpen { get; init; }

    /// <summary>Nắp hộp đang mở và có tai ở trong hộp: lúc iPhone hiện bảng.</summary>
    public bool CaseLidOpen => LidOpen && AnyInCase && InEarCount == 0;

    public short Rssi { get; init; }
    public DateTimeOffset Time { get; init; }
    public string RawHex { get; init; } = "";

    public int InEarCount => (LeftInEar ? 1 : 0) + (RightInEar ? 1 : 0);
}

/// <summary>
/// Đọc gói "Proximity Pairing" (loại 0x07) trong dữ liệu nhà sản xuất của Apple (mã hãng 0x004C).
/// Đây là gói AirPods/Beats phát ra để iPhone hiện bảng pin. Bố cục (sau mã hãng):
/// <code>
///  [0]  0x07  loại gói
///  [1]  0x19  độ dài phần còn lại
///  [2]        tiền tố
///  [3..4]     mã mẫu, little-endian (vd 0x2014 = AirPods Pro 2)
///  [5]        trạng thái: 0x02 tai đang phát ở trong tai, 0x04 cả hai ở trong hộp,
///             0x08 tai còn lại ở trong tai, 0x20 tai đang phát là tai TRÁI, 0x40 tai đang phát ở trong hộp
///             (đã đối chiếu 0x02/0x08/0x20 với AirPods thật đang đeo: trạng thái 0x0B)
///  [6]        pin hai tai: nibble thấp = tai đang phát, nibble cao = tai còn lại (0-10, 15 = không rõ)
///  [7]        nibble cao = cờ sạc (bit0 tai đang phát, bit1 tai còn lại, bit2 hộp), nibble thấp = pin hộp
///  [8]        nắp hộp: bit 0x08 = đang đóng (chưa kiểm chứng trên mọi mẫu)
///  [9]        màu, [10] chưa rõ, [11..26] phần đã mã hoá
/// </code>
/// </summary>
public static class ProximityMessage
{
    public const ushort AppleCompanyId = 0x004C;
    const byte ProximityPairingType = 0x07;

    /// <summary>Tìm và đọc gói 0x07 trong dữ liệu nhà sản xuất Apple. Trả về null nếu không phải gói của tai nghe.</summary>
    public static PodStatus? TryParse(ReadOnlySpan<byte> data, short rssi, DateTimeOffset time)
    {
        // Dữ liệu Apple có thể gồm nhiều khối [loại][độ dài][nội dung] nối nhau.
        int i = 0;
        while (i + 1 < data.Length)
        {
            byte type = data[i];
            int length = data[i + 1];
            if (type == ProximityPairingType)
                return ParseBlock(data[i..], rssi, time);
            i += 2 + length;
        }
        return null;
    }

    static PodStatus? ParseBlock(ReadOnlySpan<byte> d, short rssi, DateTimeOffset time)
    {
        if (d.Length < 9) return null;

        ushort modelId = (ushort)(d[3] | (d[4] << 8));
        byte status = d[5];
        byte battery = d[6];
        byte charge = d[7];
        byte lid = d[8];

        var model = PodModel.FromId(modelId);

        bool leftIsBroadcaster = (status & 0x20) != 0;
        int thisPod = battery & 0x0F;
        int otherPod = battery >> 4;
        int chargeFlags = charge >> 4;
        bool thisCharging = (chargeFlags & 0x01) != 0;
        bool otherCharging = (chargeFlags & 0x02) != 0;
        bool thisInEar = (status & 0x02) != 0;
        bool otherInEar = (status & 0x08) != 0;

        return new PodStatus
        {
            Model = model,
            Left = Percent(leftIsBroadcaster ? thisPod : otherPod),
            Right = Percent(leftIsBroadcaster ? otherPod : thisPod),
            Case = model.HasCase ? Percent(charge & 0x0F) : null,
            Single = Percent(thisPod),
            LeftCharging = leftIsBroadcaster ? thisCharging : otherCharging,
            RightCharging = leftIsBroadcaster ? otherCharging : thisCharging,
            CaseCharging = (chargeFlags & 0x04) != 0,
            LeftInEar = leftIsBroadcaster ? thisInEar : otherInEar,
            RightInEar = leftIsBroadcaster ? otherInEar : thisInEar,
            BothInCase = (status & 0x04) != 0,
            AnyInCase = (status & 0x44) != 0,
            LidOpen = (lid & 0x08) == 0,
            Rssi = rssi,
            Time = time,
            RawHex = Convert.ToHexString(d[..Math.Min(d.Length, 11)]),
        };
    }

    static int? Percent(int nibble) => nibble <= 10 ? nibble * 10 : null;
}
