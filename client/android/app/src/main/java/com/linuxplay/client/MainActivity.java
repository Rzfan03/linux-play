package com.linuxplay.client;

import android.os.Bundle;
import android.view.Display;
import android.view.WindowManager;
import android.webkit.JavascriptInterface;
import androidx.activity.EdgeToEdge;
import com.getcapacitor.BridgeActivity;

/**
 * Bridge native kecil untuk unlock refresh rate layar (60/90/120 Hz).
 * WebView Capacitor mengikuti display mode window, jadi Hz dipilih lewat
 * LayoutParams.preferredDisplayModeId + preferredRefreshRate. hz <= 0 berarti
 * Auto: mode dengan refresh rate tertinggi yang didukung layar.
 * Field preferred* ditambah di API baru, jadi diakses lewat reflection
 * agar tetap aman di minSdk 26.
 */
public class MainActivity extends BridgeActivity {

    private static final String PREFS = "linuxplay_native";
    private static final String KEY_HZ = "display_hz";

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        EdgeToEdge.enable(this);

        float hz = getSharedPreferences(PREFS, MODE_PRIVATE).getFloat(KEY_HZ, 0f);
        applyRefreshRate(hz);
        registerRefreshBridge();
    }

    /** Dipanggil dari JS (window.LinuxPlayNative.setRefreshRate) saat user
     *  mengganti pilihan di Settings. Disimpan agar diterapkan lagi saat start. */
    private void registerRefreshBridge() {
        try {
            if (bridge != null && bridge.getWebView() != null) {
                bridge.getWebView().addJavascriptInterface(new RefreshBridge(), "LinuxPlayNative");
            }
        } catch (Exception ignored) {
            // Tanpa bridge JS hanya menyimpan pilihan di localStorage.
        }
    }

    private final class RefreshBridge {
        @JavascriptInterface
        public void setRefreshRate(final float hz) {
            runOnUiThread(() -> {
                getSharedPreferences(PREFS, MODE_PRIVATE).edit().putFloat(KEY_HZ, hz).apply();
                applyRefreshRate(hz);
            });
        }
    }

    private void applyRefreshRate(float hz) {
        try {
            Display display = getWindowManager().getDefaultDisplay();
            if (display == null) return;
            Display.Mode best = pickMode(display.getSupportedModes(), hz);
            if (best == null) return;

            WindowManager.LayoutParams lp = getWindow().getAttributes();
            try {
                lp.getClass().getField("preferredDisplayModeId").setInt(lp, best.getModeId());
            } catch (Exception ignored) {
            }
            try {
                float rate = hz > 0 ? Math.min(hz, best.getRefreshRate()) : best.getRefreshRate();
                lp.getClass().getField("preferredRefreshRate").setFloat(lp, rate);
            } catch (Exception ignored) {
            }
            getWindow().setAttributes(lp);
        } catch (Exception ignored) {
        }
    }

    private Display.Mode pickMode(Display.Mode[] modes, float hz) {
        Display.Mode best = null;
        for (Display.Mode mode : modes) {
            if (best == null || isBetter(mode, best, hz)) {
                best = mode;
            }
        }
        return best;
    }

    private boolean isBetter(Display.Mode candidate, Display.Mode best, float hz) {
        long candidatePixels = (long) candidate.getPhysicalWidth() * candidate.getPhysicalHeight();
        long bestPixels = (long) best.getPhysicalWidth() * best.getPhysicalHeight();
        if (hz <= 0) {
            // Auto/unlock: refresh tertinggi, lalu resolusi terbesar.
            if (candidate.getRefreshRate() != best.getRefreshRate()) {
                return candidate.getRefreshRate() > best.getRefreshRate();
            }
            return candidatePixels > bestPixels;
        }
        float candidateDiff = Math.abs(candidate.getRefreshRate() - hz);
        float bestDiff = Math.abs(best.getRefreshRate() - hz);
        if (candidateDiff != bestDiff) {
            return candidateDiff < bestDiff;
        }
        if (candidate.getRefreshRate() != best.getRefreshRate()) {
            return candidate.getRefreshRate() > best.getRefreshRate();
        }
        return candidatePixels > bestPixels;
    }
}
