namespace PodPeek.Core;

/// <summary>AirPods state read from one Bluetooth LE packet.</summary>
public sealed record PodStatus
{
    public required PodModel Model { get; init; }

    /// <summary>Battery in %, 10% steps. null = no value (pod not connected to the case, or not present).</summary>
    public int? Left { get; init; }
    public int? Right { get; init; }
    public int? Case { get; init; }
    /// <summary>Battery of over-ear headphones (AirPods Max, Beats Solo...).</summary>
    public int? Single { get; init; }

    public bool LeftCharging { get; init; }
    public bool RightCharging { get; init; }
    public bool CaseCharging { get; init; }

    public bool LeftInEar { get; init; }
    public bool RightInEar { get; init; }
    public bool BothInCase { get; init; }
    /// <summary>At least one pod is in the case. The lid bit is only meaningful when this is true.</summary>
    public bool AnyInCase { get; init; }
    /// <summary>Raw lid bit. When both pods are out of the case this bit does not reflect the real lid: use <see cref="CaseLidOpen"/>.</summary>
    public bool LidOpen { get; init; }

    /// <summary>Lid is open and a pod is in the case: when the iPhone shows its pop-up.</summary>
    public bool CaseLidOpen => LidOpen && AnyInCase && InEarCount == 0;

    public short Rssi { get; init; }
    public DateTimeOffset Time { get; init; }
    public string RawHex { get; init; } = "";

    public int InEarCount => (LeftInEar ? 1 : 0) + (RightInEar ? 1 : 0);
}

/// <summary>
/// Parses the "Proximity Pairing" packet (type 0x07) in Apple manufacturer data (company id 0x004C).
/// This is the packet AirPods/Beats broadcast so the iPhone can show the battery pop-up. Layout (after the company id):
/// <code>
///  [0]  0x07  packet type
///  [1]  0x19  length of the remainder
///  [2]        prefix
///  [3..4]     model code, little-endian (e.g. 0x2014 = AirPods Pro 2)
///  [5]        status: 0x02 broadcasting pod is in ear, 0x04 both in case,
///             0x08 other pod is in ear, 0x20 broadcasting pod is the LEFT one, 0x40 broadcasting pod is in case
///             (0x02/0x08/0x20 verified against real AirPods being worn: status 0x0B)
///  [6]        pod batteries: low nibble = broadcasting pod, high nibble = other pod (0-10, 15 = unknown)
///  [7]        high nibble = charging flags (bit0 broadcasting pod, bit1 other pod, bit2 case), low nibble = case battery
///  [8]        case lid: bit 0x08 = closed (unverified on all models)
///  [9]        color, [10] unknown, [11..26] encrypted part
/// </code>
/// </summary>
public static class ProximityMessage
{
    public const ushort AppleCompanyId = 0x004C;
    const byte ProximityPairingType = 0x07;

    /// <summary>Finds and parses the 0x07 packet in Apple manufacturer data. Returns null if it is not a headset packet.</summary>
    public static PodStatus? TryParse(ReadOnlySpan<byte> data, short rssi, DateTimeOffset time)
    {
        // Apple data may contain several [type][length][payload] blocks back to back.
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
