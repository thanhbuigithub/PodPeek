namespace PodPeek.Core;

public enum PodKind
{
    /// <summary>In-ear earbuds with a charging case (AirPods, AirPods Pro, Beats Fit Pro...).</summary>
    Earbuds,
    /// <summary>Over-ear headphones or models without a case: a single battery level.</summary>
    Headphones,
}

/// <summary>Headphone model, identified from the model code in the Bluetooth LE packet.</summary>
public sealed record PodModel(ushort Id, string Name, PodKind Kind)
{
    public bool HasCase => Kind == PodKind.Earbuds;

    // Model codes come from open-source projects (OpenPods, AirPodsDesktop, LibrePods).
    // Models marked "unverified": when you have the real device, check the --scan log and fix them if wrong.
    static readonly Dictionary<ushort, PodModel> Known = new PodModel[]
    {
        new(0x2002, "AirPods", PodKind.Earbuds),
        new(0x200F, "AirPods (2nd generation)", PodKind.Earbuds),
        new(0x2013, "AirPods (3rd generation)", PodKind.Earbuds),
        new(0x2019, "AirPods 4", PodKind.Earbuds),                 // unverified
        new(0x201B, "AirPods 4 (ANC)", PodKind.Earbuds),      // unverified
        new(0x200E, "AirPods Pro", PodKind.Earbuds),
        new(0x2014, "AirPods Pro 2", PodKind.Earbuds),
        new(0x2024, "AirPods Pro 2 (USB-C)", PodKind.Earbuds),
        new(0x200A, "AirPods Max", PodKind.Headphones),
        new(0x201F, "AirPods Max (USB-C)", PodKind.Headphones),    // unverified
        new(0x200B, "Powerbeats Pro", PodKind.Earbuds),
        new(0x2011, "Beats Studio Buds", PodKind.Earbuds),
        new(0x2012, "Beats Fit Pro", PodKind.Earbuds),
        new(0x2016, "Beats Studio Buds+", PodKind.Earbuds),        // unverified
        new(0x2003, "Powerbeats3", PodKind.Headphones),
        new(0x2005, "BeatsX", PodKind.Headphones),
        new(0x2006, "Beats Solo3", PodKind.Headphones),
        new(0x2009, "Beats Studio3", PodKind.Headphones),
        new(0x200C, "Beats Solo Pro", PodKind.Headphones),
        new(0x2010, "Beats Flex", PodKind.Headphones),
    }.ToDictionary(m => m.Id);

    /// <summary>Models not in the list (e.g. 0x2036, seen on a real AirPods set) are still treated as earbuds with a case, with the generic name "AirPods".</summary>
    public static PodModel FromId(ushort id) =>
        Known.TryGetValue(id, out var model) ? model : new PodModel(id, "AirPods", PodKind.Earbuds);
}
