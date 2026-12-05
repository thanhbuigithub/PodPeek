using System.Collections.Concurrent;
using System.Runtime.InteropServices;

namespace PodPeek.Core;

public sealed record AudioEndpointInfo(string Id, string Name, bool IsOutput, bool IsActive, string AdapterId, bool CanConnect)
{
    /// <summary>High-quality music endpoint (A2DP), not the call endpoint (Hands-Free).</summary>
    public bool IsStereo => AdapterId.Contains("BTHENUM", StringComparison.OrdinalIgnoreCase)
                            && !AdapterId.Contains("BTHHFENUM", StringComparison.OrdinalIgnoreCase);
}

/// <summary>
/// Connects / disconnects a paired Bluetooth headset and makes it the default speaker.
/// Uses the same mechanism as the "Connect" button in Settings: sends a KSPROPERTY_ONESHOT_RECONNECT command
/// to the device's Bluetooth audio filter (via Core Audio + IKsControl).
/// </summary>
public static class BluetoothAudio
{
    const uint DeviceStateActive = 0x1;
    const uint DeviceStateUnplugged = 0x8;
    const uint ClsctxAll = 0x17;

    static readonly Guid KsPropSetIdBtAudio = new("7FA06C40-B8F6-4C7E-8556-E8C33A12E54D");
    const uint KsPropertyOneShotReconnect = 0;
    const uint KsPropertyOneShotDisconnect = 1;
    const uint KsPropertyTypeGet = 0x1;

    static PropertyKey PkeyDeviceFriendlyName = new(new Guid("a45c254e-df1c-4efd-8020-67d146a850e0"), 14);

    /// <summary>Enumerates Bluetooth audio endpoints (even while the headset is disconnected).</summary>
    /// <param name="trace">If not null: records each step of acquiring control (for diagnostics).</param>
    public static List<AudioEndpointInfo> ListBluetoothEndpoints(List<string>? trace = null) =>
        OnSta(() => Enumerate(trace).Select(e => e.Info).ToList());

    /// <summary>Sends the connect command. Returns the number of endpoints that received it (0 = headset not found).</summary>
    public static int Connect(string deviceName) => OnSta(() => SendOneShot(deviceName, KsPropertyOneShotReconnect));

    public static int Disconnect(string deviceName) => OnSta(() => SendOneShot(deviceName, KsPropertyOneShotDisconnect));

    /// <summary>Makes the headset's music endpoint the default speaker. Returns false if the endpoint is not ready yet.</summary>
    public static bool SetDefaultOutput(string deviceName) => OnSta(() => SetDefaultOutputCore(deviceName));

    // All Core Audio calls run on ONE dedicated STA thread. Reason (tested):
    //  - on an MTA thread, QueryInterface(IDeviceTopology) reports E_NOINTERFACE;
    //  - .NET caches COM objects per creating thread, so reusing them from another thread also fails.
    static readonly BlockingCollection<Action> WorkQueue = new();
    static readonly object WorkerGate = new();
    static Thread? _worker;

    static T OnSta<T>(Func<T> work)
    {
        if (Thread.CurrentThread == _worker) return work();
        EnsureWorker();

        T result = default!;
        Exception? error = null;
        using var done = new ManualResetEventSlim();
        WorkQueue.Add(() =>
        {
            try { result = work(); }
            catch (Exception ex) { error = ex; }
            finally { done.Set(); }
        });
        done.Wait();
        if (error != null) throw new InvalidOperationException("Error while controlling the audio device", error);
        return result;
    }

    static void EnsureWorker()
    {
        lock (WorkerGate)
        {
            if (_worker != null) return;
            _worker = new Thread(() =>
            {
                foreach (var job in WorkQueue.GetConsumingEnumerable()) job();
            }) { IsBackground = true, Name = "PodPeek audio (STA)" };
            _worker.SetApartmentState(ApartmentState.STA);
            _worker.Start();
        }
    }

    static bool SetDefaultOutputCore(string deviceName)
    {
        var target = Enumerate().Select(e => e.Info)
            .Where(e => e.IsOutput && e.IsActive && Matches(e.Name, deviceName))
            .OrderByDescending(e => e.IsStereo)
            .FirstOrDefault();
        if (target is null) return false;

        var policy = (IPolicyConfig)new PolicyConfigClient();
        try
        {
            int hr1 = policy.SetDefaultEndpoint(target.Id, ERole.Console);
            int hr2 = policy.SetDefaultEndpoint(target.Id, ERole.Multimedia);
            Log.Write($"Set default speaker: {target.Name} (0x{hr1:X8}, 0x{hr2:X8})");
            return hr1 >= 0 && hr2 >= 0;
        }
        finally
        {
            Marshal.ReleaseComObject(policy);
        }
    }

    static bool Matches(string endpointName, string deviceName) =>
        endpointName.Contains(deviceName, StringComparison.OrdinalIgnoreCase);

    static int SendOneShot(string deviceName, uint propertyId)
    {
        int sent = 0;
        foreach (var ep in Enumerate())
        {
            if (ep.Ks is null || !Matches(ep.Info.Name, deviceName)) continue;

            var prop = new KsProperty { Set = KsPropSetIdBtAudio, Id = propertyId, Flags = KsPropertyTypeGet };
            int hr = ep.Ks.KsProperty(ref prop, (uint)Marshal.SizeOf<KsProperty>(), IntPtr.Zero, 0, out _);
            Log.Write($"{(propertyId == KsPropertyOneShotReconnect ? "Connect" : "Disconnect")} → {ep.Info.Name}: 0x{hr:X8}");
            if (hr >= 0) sent++;
        }
        return sent;
    }

    sealed record Endpoint(AudioEndpointInfo Info, IKsControl? Ks);

    static List<Endpoint> Enumerate(List<string>? trace = null)
    {
        var result = new List<Endpoint>();
        var enumerator = (IMMDeviceEnumerator)new MMDeviceEnumeratorComObject();

        foreach (var flow in new[] { EDataFlow.Render, EDataFlow.Capture })
        {
            if (enumerator.EnumAudioEndpoints(flow, DeviceStateActive | DeviceStateUnplugged, out var collection) < 0) continue;
            collection.GetCount(out uint count);

            for (uint i = 0; i < count; i++)
            {
                if (collection.Item(i, out var device) < 0) continue;
                try
                {
                    var ep = Describe(enumerator, device, flow == EDataFlow.Render, trace);
                    if (ep != null) result.Add(ep);
                }
                catch (Exception ex)
                {
                    Log.Write($"Skipping an endpoint: {ex.Message}");
                }
            }
        }
        return result;
    }

    static Endpoint? Describe(IMMDeviceEnumerator enumerator, IMMDevice device, bool isOutput, List<string>? trace)
    {
        device.GetId(out string id);
        device.GetState(out uint state);

        // Which KS filter is the endpoint attached to? For Bluetooth, the filter id contains BTHENUM / BTHHFENUM.
        var topologyIid = typeof(IDeviceTopology).GUID;
        if (device.Activate(ref topologyIid, ClsctxAll, IntPtr.Zero, out object topologyObj) < 0) return null;
        var topology = (IDeviceTopology)topologyObj;
        if (topology.GetConnector(0, out var connector) < 0) return null;
        if (connector.GetDeviceIdConnectedTo(out string adapterId) < 0) return null;
        if (!adapterId.Contains("BTH", StringComparison.OrdinalIgnoreCase)) return null;

        string name = ReadFriendlyName(device) ?? id;

        trace?.Add($"── {name} ({(isOutput ? "render" : "capture")}) · {adapterId}");
        var ks = GetKsControl(enumerator, connector, trace);

        var info = new AudioEndpointInfo(id, name, isOutput, (state & DeviceStateActive) != 0, adapterId, ks != null);
        return new Endpoint(info, ks);
    }

    /// <summary>
    /// Gets IKsControl of the Bluetooth audio filter: go from the endpoint's connector to the filter at the other end,
    /// open that filter as an IMMDevice, then Activate IKsControl.
    /// (Calling IPart.Activate(IKsControl) directly returns E_NOINTERFACE on Windows 11; tested.)
    /// </summary>
    static IKsControl? GetKsControl(IMMDeviceEnumerator enumerator, IConnector connector, List<string>? trace)
    {
        var ksIid = typeof(IKsControl).GUID;

        int hr = connector.GetConnectedTo(out var other);
        trace?.Add($"   GetConnectedTo: 0x{hr:X8}");
        if (hr < 0 || other is null) return null;

        if (other is not IPart part)
        {
            trace?.Add("   Connector has no IPart");
            return null;
        }

        try
        {
            hr = part.GetTopologyObject(out var filterTopology);
            trace?.Add($"   GetTopologyObject: 0x{hr:X8}");
            if (hr < 0) return null;

            hr = filterTopology.GetDeviceId(out string filterId);
            trace?.Add($"   Filter: 0x{hr:X8} {filterId}");
            if (hr < 0) return null;

            hr = enumerator.GetDevice(filterId, out var filterDevice);
            trace?.Add($"   GetDevice(filter): 0x{hr:X8}");
            if (hr < 0) return null;

            hr = filterDevice.Activate(ref ksIid, ClsctxAll, IntPtr.Zero, out object obj2);
            trace?.Add($"   IMMDevice.Activate(IKsControl): 0x{hr:X8}");
            return hr >= 0 ? obj2 as IKsControl : null;
        }
        catch (Exception ex)
        {
            trace?.Add($"   Could not get control: {ex.Message}");
            return null;
        }
    }

    static string? ReadFriendlyName(IMMDevice device)
    {
        if (device.OpenPropertyStore(0 /* STGM_READ */, out var store) < 0) return null;
        var key = PkeyDeviceFriendlyName;
        if (store.GetValue(ref key, out var pv) < 0) return null;
        try
        {
            return pv.vt == 31 /* VT_LPWSTR */ ? Marshal.PtrToStringUni(pv.pointerValue) : null;
        }
        finally
        {
            PropVariantClear(ref pv);
        }
    }

    // ───────────────────────── COM interop (Core Audio, Device Topology, KS) ─────────────────────────

    enum EDataFlow { Render = 0, Capture = 1, All = 2 }

    enum ERole { Console = 0, Multimedia = 1, Communications = 2 }

    [StructLayout(LayoutKind.Sequential)]
    struct PropertyKey
    {
        public Guid fmtid;
        public uint pid;
        public PropertyKey(Guid f, uint p) { fmtid = f; pid = p; }
    }

    [StructLayout(LayoutKind.Explicit)]
    struct PropVariant
    {
        [FieldOffset(0)] public ushort vt;
        [FieldOffset(8)] public IntPtr pointerValue;
        [FieldOffset(16)] public IntPtr padding;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct KsProperty
    {
        public Guid Set;
        public uint Id;
        public uint Flags;
    }

    [DllImport("ole32.dll")]
    static extern int PropVariantClear(ref PropVariant pvar);

    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
    class MMDeviceEnumeratorComObject { }

    [ComImport, Guid("870af99c-171d-4f9e-af0d-e63df40c2bc9")]
    class PolicyConfigClient { }

    [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceEnumerator
    {
        [PreserveSig] int EnumAudioEndpoints(EDataFlow dataFlow, uint stateMask, out IMMDeviceCollection devices);
        [PreserveSig] int GetDefaultAudioEndpoint(EDataFlow dataFlow, ERole role, out IMMDevice device);
        [PreserveSig] int GetDevice([MarshalAs(UnmanagedType.LPWStr)] string id, out IMMDevice device);
        [PreserveSig] int RegisterEndpointNotificationCallback(IntPtr client);
        [PreserveSig] int UnregisterEndpointNotificationCallback(IntPtr client);
    }

    [ComImport, Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceCollection
    {
        [PreserveSig] int GetCount(out uint count);
        [PreserveSig] int Item(uint index, out IMMDevice device);
    }

    [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDevice
    {
        [PreserveSig] int Activate(ref Guid iid, uint clsCtx, IntPtr activationParams, [MarshalAs(UnmanagedType.IUnknown)] out object instance);
        [PreserveSig] int OpenPropertyStore(uint access, out IPropertyStore store);
        [PreserveSig] int GetId([MarshalAs(UnmanagedType.LPWStr)] out string id);
        [PreserveSig] int GetState(out uint state);
    }

    [ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPropertyStore
    {
        [PreserveSig] int GetCount(out uint count);
        [PreserveSig] int GetAt(uint index, out PropertyKey key);
        [PreserveSig] int GetValue(ref PropertyKey key, out PropVariant value);
        [PreserveSig] int SetValue(ref PropertyKey key, ref PropVariant value);
        [PreserveSig] int Commit();
    }

    [ComImport, Guid("2A07407E-6497-4A18-9787-32F79BD0D98F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IDeviceTopology
    {
        [PreserveSig] int GetConnectorCount(out uint count);
        [PreserveSig] int GetConnector(uint index, out IConnector connector);
        [PreserveSig] int GetSubunitCount(out uint count);
        [PreserveSig] int GetSubunit(uint index, out IntPtr subunit);
        [PreserveSig] int GetPartById(uint id, out IntPtr part);
        [PreserveSig] int GetDeviceId([MarshalAs(UnmanagedType.LPWStr)] out string id);
        [PreserveSig] int GetSignalPath(IntPtr from, IntPtr to, [MarshalAs(UnmanagedType.Bool)] bool rejectMixedPaths, out IntPtr parts);
    }

    [ComImport, Guid("9c2c4058-23f5-41de-877a-df3af236a09e"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IConnector
    {
        [PreserveSig] int GetConnectorType(out int type);
        [PreserveSig] int GetDataFlow(out int flow);
        [PreserveSig] int ConnectTo(IntPtr connectTo);
        [PreserveSig] int Disconnect();
        [PreserveSig] int IsConnected([MarshalAs(UnmanagedType.Bool)] out bool connected);
        [PreserveSig] int GetConnectedTo(out IConnector connectedTo);
        [PreserveSig] int GetConnectorIdConnectedTo([MarshalAs(UnmanagedType.LPWStr)] out string id);
        [PreserveSig] int GetDeviceIdConnectedTo([MarshalAs(UnmanagedType.LPWStr)] out string id);
    }

    [ComImport, Guid("AE2DE0E4-5BCA-4F2D-AA46-5D13F8FDB3A9"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPart
    {
        [PreserveSig] int GetName([MarshalAs(UnmanagedType.LPWStr)] out string name);
        [PreserveSig] int GetLocalId(out uint id);
        [PreserveSig] int GetGlobalId([MarshalAs(UnmanagedType.LPWStr)] out string id);
        [PreserveSig] int GetPartType(out int type);
        [PreserveSig] int GetSubType(out Guid subType);
        [PreserveSig] int GetControlInterfaceCount(out uint count);
        [PreserveSig] int GetControlInterface(uint index, out IntPtr control);
        [PreserveSig] int EnumPartsIncoming(out IntPtr parts);
        [PreserveSig] int EnumPartsOutgoing(out IntPtr parts);
        [PreserveSig] int GetTopologyObject(out IDeviceTopology topology);
        [PreserveSig] int Activate(uint clsContext, ref Guid iid, [MarshalAs(UnmanagedType.IUnknown)] out object instance);
        [PreserveSig] int RegisterControlChangeCallback(ref Guid iid, IntPtr notify);
        [PreserveSig] int UnregisterControlChangeCallback(IntPtr notify);
    }

    [ComImport, Guid("28F54685-06FD-11D2-B27A-00A0C9223196"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IKsControl
    {
        [PreserveSig] int KsProperty(ref KsProperty property, uint propertyLength, IntPtr propertyData, uint dataLength, out uint bytesReturned);
        [PreserveSig] int KsMethod(IntPtr method, uint methodLength, IntPtr methodData, uint dataLength, out uint bytesReturned);
        [PreserveSig] int KsEvent(IntPtr ksEvent, uint eventLength, IntPtr eventData, uint dataLength, out uint bytesReturned);
    }

    /// <summary>Undocumented Windows interface for changing the default audio device (used from Windows 7 to date).</summary>
    [ComImport, Guid("f8679f50-850a-41cf-9c72-430f290290c8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPolicyConfig
    {
        [PreserveSig] int GetMixFormat([MarshalAs(UnmanagedType.LPWStr)] string device, IntPtr format);
        [PreserveSig] int GetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string device, [MarshalAs(UnmanagedType.Bool)] bool isDefault, IntPtr format);
        [PreserveSig] int ResetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string device);
        [PreserveSig] int SetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string device, IntPtr endpointFormat, IntPtr mixFormat);
        [PreserveSig] int GetProcessingPeriod([MarshalAs(UnmanagedType.LPWStr)] string device, [MarshalAs(UnmanagedType.Bool)] bool isDefault, IntPtr defaultPeriod, IntPtr minimumPeriod);
        [PreserveSig] int SetProcessingPeriod([MarshalAs(UnmanagedType.LPWStr)] string device, IntPtr period);
        [PreserveSig] int GetShareMode([MarshalAs(UnmanagedType.LPWStr)] string device, IntPtr mode);
        [PreserveSig] int SetShareMode([MarshalAs(UnmanagedType.LPWStr)] string device, IntPtr mode);
        [PreserveSig] int GetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string device, [MarshalAs(UnmanagedType.Bool)] bool fxStore, IntPtr key, IntPtr value);
        [PreserveSig] int SetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string device, [MarshalAs(UnmanagedType.Bool)] bool fxStore, IntPtr key, IntPtr value);
        [PreserveSig] int SetDefaultEndpoint([MarshalAs(UnmanagedType.LPWStr)] string device, ERole role);
        [PreserveSig] int SetEndpointVisibility([MarshalAs(UnmanagedType.LPWStr)] string device, [MarshalAs(UnmanagedType.Bool)] bool visible);
    }
}
