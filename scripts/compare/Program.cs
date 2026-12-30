// Measurement adapter only. Nothing in the Rust client links to this code.
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Reflection;
using System.Text.Json;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using OpenTRCC.App;
using OpenTRCC.App.Services;
using OpenTRCC.Core.Data;
using OpenTRCC.Core.Encoding;
using OpenTRCC.Core.Imaging;
using OpenTRCC.Core.Rendering;
using OpenTRCC.Core.Themes;
using SkiaSharp;

static class StartupHook
{
    [STAThread]
    static int Main(string[] args)
    {
        CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
        if (args is ["bench", var file, var count, var warmup, var png])
        {
            Benchmark(file, int.Parse(count), int.Parse(warmup), png);
            return 0;
        }
        if (args is ["pixels", var original, var candidate, var wire])
        {
            CheckPixels(original, candidate, wire);
            return 0;
        }
        return 2;
    }

    // Separate raster differences from protocol differences. Re-encode the exact
    // same opaque pixels through the original encoder, outside the timing loop.
    static void CheckPixels(string original, string candidate, string wire)
    {
        var format = new SKImageInfo(320, 240, SKColorType.Bgra8888, SKAlphaType.Premul);
        using var left = SKBitmap.Decode(original, format) ?? throw new InvalidDataException(original);
        using var right = SKBitmap.Decode(candidate, format) ?? throw new InvalidDataException(candidate);
        var a = left.GetPixelSpan();
        var b = right.GetPixelSpan();
        long error = 0;
        int changed = 0, over16 = 0;
        for (int i = 0; i < a.Length; i += 4)
        {
            if (a[i + 3] != 255 || b[i + 3] != 255) throw new InvalidDataException("Expected opaque output");
            int max = 0;
            for (int k = 0; k < 3; k++)
            {
                var delta = Math.Abs(a[i + k] - b[i + k]);
                error += delta;
                max = Math.Max(max, delta);
            }
            if (max > 0) changed++;
            if (max > 16) over16++;
        }
        byte[] expected = new byte[FrameAssembler.RoundUp(FrameAssembler.HeaderSize + 153600, 512)];
        FrameAssembler.WriteHeader(expected, 240, 320, FrameEncoding.Rgb565, 153600);
        Rgb565Encoder.EncodeOrientedTo(b, 320, 240, 90, FlipMode.None,
            Rgb565ByteOrder.LittleEndian, expected.AsSpan(FrameAssembler.HeaderSize, 153600));
        var actual = File.ReadAllBytes(wire);
        Console.WriteLine(JsonSerializer.Serialize(new { pixels = a.Length / 4, changed, over16,
            mae = error / (a.Length / 4 * 3d), bytes = actual.Length, equal = actual.SequenceEqual(expected),
            sha256 = Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(actual)) }));
    }

    // Invoked only by the isolated reference process, so WPF can use its original BAML resources.
    public static void Initialize()
    {
        Environment.SetEnvironmentVariable("DOTNET_STARTUP_HOOKS", null);
        if (Environment.GetCommandLineArgs() is not [_, "--no-display", "--tray", var mode, var output, var seconds]
            || mode is not ("screens" or "profile")) throw new ArgumentException("Invalid test host arguments");
        var dir = Directory.CreateDirectory(output).FullName;
        var data = Path.Combine(dir, "profile-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(data);
        Environment.SetEnvironmentVariable("OPENTRCC_DATA_DIRECTORY", data);
        Directory.SetCurrentDirectory(data);
        File.WriteAllText(Path.Combine(data, "settings.json"),
            """{"StartStreamingOnLaunch":false,"StartInTray":true,"ShowFps":false,"ThemeId":"overview-320x240"}""");
        Dispatcher.CurrentDispatcher.BeginInvoke(DispatcherPriority.ApplicationIdle, new Action(async () =>
        {
            var app = (App)Application.Current;
            try
            {
                await Workload(app, dir, mode == "screens", int.Parse(seconds));
                app.Shutdown(0);
            }
            catch (Exception ex)
            {
                Console.Error.WriteLine(ex);
                app.Shutdown(1);
            }
        }));
    }

    static object? Call(object obj, string name, params object[] args) => obj.GetType()
        .GetMethod(name, BindingFlags.Instance | BindingFlags.NonPublic)!.Invoke(obj, args);

    static async Task Workload(App app, string dir, bool capture, int seconds)
    {
        var display = (DisplayService)typeof(App).GetField("_display", BindingFlags.Instance | BindingFlags.NonPublic)!.GetValue(app)!;
        using var process = Process.GetCurrentProcess();
        using var report = new StreamWriter(Path.Combine(dir, "samples.csv"));
        report.WriteLine("phase,seconds,ws_mib,private_mib,cpu_ms,handles,process_ms");
        string[] phases = capture ? ["overview", "themes", "editor", "settings", "inventory"] : ["cold-tray", "overview", "editor", "hidden"];
        foreach (var phase in phases)
        {
            var clock = Stopwatch.StartNew();
            if (phase == "overview") Call(app, "Restore");
            else if (phase == "inventory")
            {
                app.MainWindow.Close();
                display.SetPageDemand(false, false, true, false, null, null);
            }
            else if (phase == "hidden") app.MainWindow.Close();
            else if (phase != "cold-tray") Call(app.MainWindow, "SelectPage", phase);
            while (true)
            {
                if (display.Requested) throw new InvalidOperationException("Unexpected streaming request");
                process.Refresh();
                var t = clock.Elapsed.TotalSeconds;
                var age = (DateTime.UtcNow - process.StartTime.ToUniversalTime()).TotalMilliseconds;
                report.WriteLine($"{phase},{t:F3},{process.WorkingSet64 / 1048576d:F2},{process.PrivateMemorySize64 / 1048576d:F2},{process.TotalProcessorTime.TotalMilliseconds:F2},{process.HandleCount},{age:F2}");
                if (t >= seconds) break;
                await Task.Delay(Math.Clamp((int)Math.Ceiling((seconds - t) * 1000), 1, 250));
            }
            report.Flush();
            if (!capture) continue;
            if (phase == "inventory")
            {
                var snap = display.CurrentSnapshot;
                var ids = display.Descriptors.Select(d => d.Id).Distinct().Order().ToArray();
                File.WriteAllText(Path.Combine(dir, "sensor-ids.json"), JsonSerializer.Serialize(new {
                    ids, available = ids.Where(id => !snap.Find(id).IsMissing).ToArray()
                }));
                continue;
            }
            var window = app.MainWindow;
            window.UpdateLayout();
            var dpi = VisualTreeHelper.GetDpi(window);
            var bitmap = new RenderTargetBitmap((int)Math.Ceiling(window.ActualWidth * dpi.DpiScaleX),
                (int)Math.Ceiling(window.ActualHeight * dpi.DpiScaleY), dpi.PixelsPerInchX, dpi.PixelsPerInchY, PixelFormats.Pbgra32);
            bitmap.Render(window);
            var encoder = new PngBitmapEncoder();
            encoder.Frames.Add(BitmapFrame.Create(bitmap));
            using var image = File.Create(Path.Combine(dir, phase + ".png"));
            encoder.Save(image);
        }
        if (app.MainWindow is not null) app.MainWindow.Close();
    }

    static void Benchmark(string file, int frames, int warmup, string png)
    {
        var theme = ThemeJson.Load(file);
        var sample = SensorSnapshot.Sample(new DateTimeOffset(new DateTime(2026, 1, 15, 16, 28, 32, DateTimeKind.Local)));
        using var renderer = new ThemeRenderer { BaseDirectory = Path.GetDirectoryName(file) };
        using var bitmap = new SKBitmap(new SKImageInfo(320, 240, SKColorType.Bgra8888, SKAlphaType.Premul));
        using var canvas = new SKCanvas(bitmap);
        byte[] packet = new byte[FrameAssembler.RoundUp(FrameAssembler.HeaderSize + 153600, 512)];
        double[] times = new double[frames];
        for (int i = -warmup; i < frames; i++)
        {
            var elapsed = TimeSpan.FromMilliseconds(Math.Max(i, 0) * 50);
            var start = Stopwatch.GetTimestamp();
            renderer.RenderInto(canvas, bitmap, theme, sample, elapsed);
            FrameAssembler.WriteHeader(packet, 240, 320, FrameEncoding.Rgb565, 153600);
            Rgb565Encoder.EncodeOrientedTo(bitmap.GetPixelSpan(), 320, 240, 90, FlipMode.None,
                Rgb565ByteOrder.LittleEndian, packet.AsSpan(FrameAssembler.HeaderSize, 153600));
            if (i >= 0) times[i] = Stopwatch.GetElapsedTime(start).TotalMilliseconds;
        }
        using var encoded = bitmap.Encode(SKEncodedImageFormat.Png, 100);
        using var dest = File.Create(png);
        encoded.SaveTo(dest);
        Array.Sort(times);
        Console.WriteLine(JsonSerializer.Serialize(new { theme = theme.Id, frames, packet_bytes = packet.Length,
            mean_ms = times.Average(), p95_ms = times[(frames * 95 + 99) / 100 - 1] }));
    }
}
