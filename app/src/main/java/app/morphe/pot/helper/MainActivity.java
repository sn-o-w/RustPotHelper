/*
 * Copyright 2026 RustPotHelper contributors.
 * Based on PotHelper by Morphe (https://github.com/MorpheApp/PotHelper), Apache License 2.0.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

package app.morphe.pot.helper;

import android.app.Activity;
import android.content.ComponentName;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.util.TypedValue;
import android.widget.LinearLayout;
import android.widget.Switch;
import android.widget.TextView;

/** Opened from the system app info screen: version, a native self test and the icon switch. */
@SuppressWarnings("deprecation")
public class MainActivity extends Activity {

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        final int pad = dp(24);
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setPadding(pad, pad, pad, pad);
        // The window is edge to edge on recent Android versions.
        root.setOnApplyWindowInsetsListener((view, insets) -> {
            view.setPadding(
                    pad + insets.getSystemWindowInsetLeft(),
                    pad + insets.getSystemWindowInsetTop(),
                    pad + insets.getSystemWindowInsetRight(),
                    pad + insets.getSystemWindowInsetBottom());
            return insets;
        });

        root.addView(text(getString(R.string.app_name), 28));
        root.addView(text(getString(R.string.app_version, versionName()), 16));
        root.addView(text(getString(R.string.app_description), 16));
        root.addView(text(selfTest(), 16));

        Switch showIcon = new Switch(this);
        showIcon.setText(R.string.show_icon);
        showIcon.setChecked(isLauncherIconShown());
        showIcon.setOnCheckedChangeListener((button, shown) -> setLauncherIconShown(shown));
        root.addView(showIcon);

        setContentView(root);
    }

    private int dp(int value) {
        return (int) TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP, value, getResources().getDisplayMetrics());
    }

    private TextView text(String value, int sp) {
        TextView view = new TextView(this);
        view.setText(value);
        view.setTextSize(TypedValue.COMPLEX_UNIT_SP, sp);
        view.setPadding(0, 0, 0, dp(16));
        return view;
    }

    private String versionName() {
        try {
            return getPackageManager().getPackageInfo(getPackageName(), 0).versionName;
        } catch (PackageManager.NameNotFoundException ex) {
            return "?";
        }
    }

    private String selfTest() {
        int length;
        try {
            length = NativeBinder.selfTest();
        } catch (Throwable t) {
            length = -1;
        }
        return length > 0
                ? getString(R.string.self_test_ok, length)
                : getString(R.string.self_test_failed);
    }

    private ComponentName launcherAlias() {
        return new ComponentName(this, getPackageName() + ".Launcher");
    }

    private boolean isLauncherIconShown() {
        return getPackageManager().getComponentEnabledSetting(launcherAlias())
                == PackageManager.COMPONENT_ENABLED_STATE_ENABLED;
    }

    private void setLauncherIconShown(boolean shown) {
        getPackageManager().setComponentEnabledSetting(
                launcherAlias(),
                shown
                        ? PackageManager.COMPONENT_ENABLED_STATE_ENABLED
                        : PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                PackageManager.DONT_KILL_APP);
    }
}
