package com.nadizin.xconversion;

import android.app.Activity;
import android.app.DownloadManager;
import android.app.NativeActivity;
import android.content.ClipData;
import android.content.ContentValues;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.widget.Toast;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;

/**
 * NativeActivity subclass used by the pure-Rust egui AMOLED interface.
 *
 * Provides the system file picker (Storage Access Framework), safe-area
 * insets for edge-to-edge Android versions, system bar appearance updates
 * and exporting converted/compressed files to the public Downloads/XConversion folder.
 */
public class XConversionActivity extends NativeActivity {
    private static final int REQUEST_PICK_FILES = 42021;

    private final ArrayList<String> pendingPicked = new ArrayList<>();
    private volatile boolean pickerActive = false;
    private volatile int insetLeft = 0;
    private volatile int insetTop = 0;
    private volatile int insetRight = 0;
    private volatile int insetBottom = 0;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setupWindow();
    }

    private void setupWindow() {
        final Window window = getWindow();
        window.setStatusBarColor(0x00000000);
        window.setNavigationBarColor(0x00000000);
        if (Build.VERSION.SDK_INT >= 29) {
            window.setStatusBarContrastEnforced(false);
            window.setNavigationBarContrastEnforced(false);
        }

        final View decor = window.getDecorView();
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false);
        } else {
            decor.setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                    | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                    | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }

        decor.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
            @Override
            public WindowInsets onApplyWindowInsets(View v, WindowInsets insets) {
                if (Build.VERSION.SDK_INT >= 30) {
                    Insets i = insets.getInsets(
                            WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
                    insetLeft = i.left;
                    insetTop = i.top;
                    insetRight = i.right;
                    insetBottom = i.bottom;
                } else {
                    insetLeft = insets.getSystemWindowInsetLeft();
                    insetTop = insets.getSystemWindowInsetTop();
                    insetRight = insets.getSystemWindowInsetRight();
                    insetBottom = insets.getSystemWindowInsetBottom();
                }
                return insets;
            }
        });
        decor.requestApplyInsets();
    }

    public String getNativeLibDir() {
        return getApplicationInfo().nativeLibraryDir;
    }

    public String getSystemLanguage() {
        java.util.Locale loc = java.util.Locale.getDefault();
        if (loc == null) {
            return "";
        }
        String lang = loc.getLanguage();
        return lang != null ? lang : "";
    }

    public int[] getInsetsDp() {
        float density = getResources().getDisplayMetrics().density;
        if (density <= 0f) {
            density = 1f;
        }
        return new int[] {
                Math.round(insetLeft / density),
                Math.round(insetTop / density),
                Math.round(insetRight / density),
                Math.round(insetBottom / density)
        };
    }

    public void setLightSystemBars(final boolean light) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    final Window window = getWindow();
                    final View decor = window.getDecorView();
                    int baseFlags = View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                            | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                            | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION;
                    if (Build.VERSION.SDK_INT >= 30) {
                        WindowInsetsController controller = window.getInsetsController();
                        if (controller != null) {
                            int mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                                    | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                            int appearance = light ? mask : 0;
                            controller.setSystemBarsAppearance(appearance, mask);
                        }
                    } else {
                        int flags = baseFlags;
                        if (light) {
                            flags |= View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
                            if (Build.VERSION.SDK_INT >= 26) {
                                flags |= View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
                            }
                        }
                        decor.setSystemUiVisibility(flags);
                    }
                } catch (Exception ignored) {
                }
            }
        });
    }

    public void pickFiles() {
        pickerActive = true;
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                    intent.addCategory(Intent.CATEGORY_OPENABLE);
                    intent.setType("*/*");
                    intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
                    intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                    startActivityForResult(intent, REQUEST_PICK_FILES);
                } catch (Exception e) {
                    pickerActive = false;
                    boolean isPt = getSystemLanguage().toLowerCase().startsWith("pt");
                    String msg = isPt
                            ? "Não foi possível abrir o seletor de arquivos: " + e.getMessage()
                            : "Could not open file picker: " + e.getMessage();
                    Toast.makeText(XConversionActivity.this, msg, Toast.LENGTH_LONG).show();
                }
            }
        });
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != REQUEST_PICK_FILES) {
            return;
        }
        if (resultCode != Activity.RESULT_OK || data == null) {
            pickerActive = false;
            return;
        }

        final ArrayList<Uri> uris = new ArrayList<>();
        ClipData clip = data.getClipData();
        if (clip != null) {
            for (int i = 0; i < clip.getItemCount(); i++) {
                Uri uri = clip.getItemAt(i).getUri();
                if (uri != null) {
                    uris.add(uri);
                }
            }
        } else if (data.getData() != null) {
            uris.add(data.getData());
        }
        if (uris.isEmpty()) {
            pickerActive = false;
            return;
        }

        final File baseDir = new File(getCacheDir(), "picked_" + System.currentTimeMillis());
        new Thread(new Runnable() {
            @Override
            public void run() {
                ArrayList<String> copied = new ArrayList<>();
                if (!baseDir.exists()) {
                    baseDir.mkdirs();
                }
                for (Uri uri : uris) {
                    String path = copyUriToCache(uri, baseDir);
                    if (path != null) {
                        copied.add(path);
                    }
                }
                final ArrayList<String> result = copied;
                runOnUiThread(new Runnable() {
                    @Override
                    public void run() {
                        synchronized (pendingPicked) {
                            pendingPicked.addAll(result);
                        }
                        pickerActive = false;
                    }
                });
            }
        }).start();
    }

    private String copyUriToCache(Uri uri, File dir) {
        InputStream in = null;
        OutputStream out = null;
        try {
            String name = null;
            Cursor cursor = getContentResolver().query(
                    uri, new String[] { OpenableColumns.DISPLAY_NAME }, null, null, null);
            if (cursor != null) {
                try {
                    if (cursor.moveToFirst()) {
                        int idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                        if (idx >= 0) {
                            name = cursor.getString(idx);
                        }
                    }
                } finally {
                    cursor.close();
                }
            }
            if (name == null || name.trim().isEmpty()) {
                name = uri.getLastPathSegment();
            }
            if (name == null || name.trim().isEmpty()) {
                name = "arquivo";
            }
            name = name.replace('/', '_').replace('\\', '_').replace('\0', '_');

            File outFile = new File(dir, name);
            int counter = 1;
            while (outFile.exists()) {
                int dot = name.lastIndexOf('.');
                String stem = dot > 0 ? name.substring(0, dot) : name;
                String ext = dot > 0 ? name.substring(dot) : "";
                outFile = new File(dir, stem + "_" + (counter++) + ext);
            }

            in = getContentResolver().openInputStream(uri);
            if (in == null) {
                return null;
            }
            out = new FileOutputStream(outFile);
            copyStream(in, out);
            return outFile.getAbsolutePath();
        } catch (Exception e) {
            return null;
        } finally {
            closeQuietly(in);
            closeQuietly(out);
        }
    }

    public String[] takePickedFiles() {
        synchronized (pendingPicked) {
            String[] result = pendingPicked.toArray(new String[0]);
            pendingPicked.clear();
            return result;
        }
    }

    public boolean isPickerActive() {
        return pickerActive;
    }

    public String exportToDownloads(String srcPath, String displayName) {
        InputStream in = null;
        OutputStream out = null;
        try {
            File src = new File(srcPath);
            if (!src.exists() || !src.isFile()) {
                return null;
            }
            String safeName = displayName.replace('/', '_').replace('\\', '_').replace('\0', '_');

            if (Build.VERSION.SDK_INT >= 29) {
                ContentValues values = new ContentValues();
                values.put(MediaStore.MediaColumns.DISPLAY_NAME, safeName);
                values.put(MediaStore.MediaColumns.MIME_TYPE, guessMimeType(safeName));
                values.put(MediaStore.MediaColumns.RELATIVE_PATH,
                        Environment.DIRECTORY_DOWNLOADS + "/XConversion");
                Uri uri = getContentResolver().insert(
                        MediaStore.Downloads.EXTERNAL_CONTENT_URI, values);
                if (uri == null) {
                    return null;
                }
                in = new FileInputStream(src);
                out = getContentResolver().openOutputStream(uri);
                if (out == null) {
                    return null;
                }
                copyStream(in, out);
                return "Downloads/XConversion/" + safeName;
            } else {
                File dir = getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS);
                if (dir == null) {
                    dir = getCacheDir();
                }
                File sub = new File(dir, "XConversion");
                if (!sub.exists()) {
                    sub.mkdirs();
                }
                File dst = new File(sub, safeName);
                in = new FileInputStream(src);
                out = new FileOutputStream(dst);
                copyStream(in, out);
                return dst.getAbsolutePath();
            }
        } catch (Exception e) {
            return null;
        } finally {
            closeQuietly(in);
            closeQuietly(out);
        }
    }

    private static void closeQuietly(java.io.Closeable c) {
        if (c != null) {
            try {
                c.close();
            } catch (Exception ignored) {
            }
        }
    }

    private static void copyStream(InputStream in, OutputStream out) throws Exception {
        byte[] buffer = new byte[64 * 1024];
        int read;
        while ((read = in.read(buffer)) > 0) {
            out.write(buffer, 0, read);
        }
        out.flush();
    }

    private static String guessMimeType(String name) {
        String lower = name.toLowerCase();
        if (lower.endsWith(".mp4") || lower.endsWith(".m4v")) return "video/mp4";
        if (lower.endsWith(".mkv")) return "video/x-matroska";
        if (lower.endsWith(".webm")) return "video/webm";
        if (lower.endsWith(".avi")) return "video/x-msvideo";
        if (lower.endsWith(".mov")) return "video/quicktime";
        if (lower.endsWith(".gif")) return "image/gif";
        if (lower.endsWith(".png")) return "image/png";
        if (lower.endsWith(".jpg") || lower.endsWith(".jpeg")) return "image/jpeg";
        if (lower.endsWith(".webp")) return "image/webp";
        if (lower.endsWith(".avif")) return "image/avif";
        if (lower.endsWith(".bmp")) return "image/bmp";
        if (lower.endsWith(".ico")) return "image/x-icon";
        if (lower.endsWith(".tif") || lower.endsWith(".tiff")) return "image/tiff";
        if (lower.endsWith(".svg")) return "image/svg+xml";
        if (lower.endsWith(".mp3")) return "audio/mpeg";
        if (lower.endsWith(".m4a")) return "audio/mp4";
        if (lower.endsWith(".opus") || lower.endsWith(".ogg")) return "audio/ogg";
        if (lower.endsWith(".flac")) return "audio/flac";
        if (lower.endsWith(".wav")) return "audio/wav";
        if (lower.endsWith(".pdf")) return "application/pdf";
        if (lower.endsWith(".json")) return "application/json";
        if (lower.endsWith(".yaml") || lower.endsWith(".yml")) return "application/x-yaml";
        if (lower.endsWith(".toml")) return "application/toml";
        if (lower.endsWith(".csv")) return "text/csv";
        if (lower.endsWith(".txt")) return "text/plain";
        if (lower.endsWith(".html") || lower.endsWith(".htm")) return "text/html";
        if (lower.endsWith(".zip")) return "application/zip";
        if (lower.endsWith(".7z")) return "application/x-7z-compressed";
        if (lower.endsWith(".gz") || lower.endsWith(".tgz")) return "application/gzip";
        if (lower.endsWith(".tar")) return "application/x-tar";
        if (lower.endsWith(".zst")) return "application/zstd";
        if (lower.endsWith(".xz")) return "application/x-xz";
        if (lower.endsWith(".br")) return "application/x-brotli";
        if (lower.endsWith(".bz2")) return "application/x-bzip2";
        if (lower.endsWith(".docx")) return "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
        if (lower.endsWith(".xlsx")) return "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
        if (lower.endsWith(".pptx")) return "application/vnd.openxmlformats-officedocument.presentationml.presentation";
        return "application/octet-stream";
    }

    public void openDownloads() {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    Intent intent = new Intent(DownloadManager.ACTION_VIEW_DOWNLOADS);
                    intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                    startActivity(intent);
                } catch (Exception e) {
                    boolean isPt = getSystemLanguage().toLowerCase().startsWith("pt");
                    String msg = isPt
                            ? "Arquivos salvos em Downloads/XConversion"
                            : "Files saved in Downloads/XConversion";
                    Toast.makeText(XConversionActivity.this, msg, Toast.LENGTH_LONG).show();
                }
            }
        });
    }
}
