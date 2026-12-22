# The SHA-256 of every file below a folder of the stick, as `sha256sum` prints
# it, read from the stick itself: past Windows' cache, which still holds what
# was just written and would agree with it whatever the stick kept
# (`ci/measure.sh stick`).
param([Parameter(Mandatory)][string]$Dir)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using Microsoft.Win32.SafeHandles;

public static class Unbuffered {
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFileW(string name, uint access, uint share,
        IntPtr security, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool ReadFile(SafeFileHandle file, IntPtr buffer, int size, out int read,
        IntPtr overlapped);

    public static string Sha256(string path) {
        const int Size = 1 << 20, Sector = 4096;
        // GENERIC_READ, FILE_SHARE_READ, OPEN_EXISTING, FILE_FLAG_NO_BUFFERING,
        // which wants the buffer aligned to a sector.
        using (var file = CreateFileW(path, 0x80000000, 1, IntPtr.Zero, 3, 0x20000000, IntPtr.Zero))
        using (var sha = SHA256.Create()) {
            if (file.IsInvalid) throw new Win32Exception();
            var memory = Marshal.AllocHGlobal(Size + Sector);
            try {
                var buffer = new IntPtr((memory.ToInt64() + Sector - 1) / Sector * Sector);
                var bytes = new byte[Size];
                for (;;) {
                    int read;
                    if (!ReadFile(file, buffer, Size, out read, IntPtr.Zero))
                        throw new Win32Exception();
                    if (read == 0) break;
                    Marshal.Copy(buffer, bytes, 0, read);
                    sha.TransformBlock(bytes, 0, read, null, 0);
                }
                sha.TransformFinalBlock(bytes, 0, 0);
                return BitConverter.ToString(sha.Hash).Replace("-", "").ToLowerInvariant();
            } finally { Marshal.FreeHGlobal(memory); }
        }
    }
}
'@
$root = (Get-Item $Dir).FullName.TrimEnd('\') + '\'
foreach ($file in Get-ChildItem $Dir -File -Recurse) {
    '{0}  {1}' -f [Unbuffered]::Sha256($file.FullName),
        ($file.FullName.Substring($root.Length) -replace '\\', '/')
}
