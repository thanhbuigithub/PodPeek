using System.IO;
namespace PodPeek.Core;

/// <summary>Simple logging to %APPDATA%\PodPeek\log.txt.</summary>
public static class Log
{
    static readonly object Gate = new();

    public static string Folder { get; } =
        System.IO.Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "PodPeek");

    public static string FilePath => System.IO.Path.Combine(Folder, "log.txt");

    public static void Write(string message)
    {
        try
        {
            lock (Gate)
            {
                Directory.CreateDirectory(Folder);
                var file = new FileInfo(FilePath);
                if (file.Exists && file.Length > 1_000_000) file.Delete();
                File.AppendAllText(FilePath, $"{DateTime.Now:yyyy-MM-dd HH:mm:ss.fff}  {message}{Environment.NewLine}");
            }
        }
        catch
        {
            // If logging fails, ignore it; never crash the app.
        }
    }
}
