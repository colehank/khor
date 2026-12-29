package dev.khor.rebuild.terminal;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.res.Configuration;
import android.graphics.Typeface;
import android.os.Build;
import android.os.Bundle;
import android.text.InputType;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import java.util.function.Consumer;
import static android.view.ViewGroup.LayoutParams.MATCH_PARENT;
import static android.view.ViewGroup.LayoutParams.WRAP_CONTENT;

/** One native canvas with platform controls and the same opaque palette as UIKit. */
abstract class MobileScreen extends Activity {
    private int paper, ink, muted, rule, caption, body, head;
    private LinearLayout root, content;
    private TextView footer;
    private Runnable back;
    private AlertDialog dialog;
    int gap;
    boolean busy;

    @Override public void onCreate(Bundle state) {
        boolean dark = (getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
                == Configuration.UI_MODE_NIGHT_YES;
        setTheme(dark ? android.R.style.Theme_Material_NoActionBar : android.R.style.Theme_Material_Light_NoActionBar);
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        int[] tokens = Ghostty.theme(dark);
        paper = Integer.rotateRight(tokens[0], 8);
        ink = Integer.rotateRight(tokens[1], 8);
        muted = Integer.rotateRight(tokens[5], 8);
        rule = Integer.rotateRight(tokens[6], 8);
        gap = dp(tokens[3]);
        body = tokens[4];
        caption = tokens[7];
        head = dp(tokens[8]);
        getWindow().setStatusBarColor(paper);
        if (!dark) {
            int flags = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
            if (Build.VERSION.SDK_INT >= 26) {
                getWindow().setNavigationBarColor(paper);
                flags |= View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
            }
            getWindow().getDecorView().setSystemUiVisibility(flags);
        }
        root = column();
        root.setBackgroundColor(paper);
        root.setOnApplyWindowInsetsListener((view, insets) -> {
            view.setPadding(insets.getSystemWindowInsetLeft(), insets.getSystemWindowInsetTop(),
                    insets.getSystemWindowInsetRight(), insets.getSystemWindowInsetBottom());
            return insets;
        });
        if (Build.VERSION.SDK_INT >= 26)
            root.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
        if (Build.VERSION.SDK_INT >= 30)
            root.setImportantForContentCapture(View.IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS);
        if (Build.VERSION.SDK_INT >= 33)
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                    android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT, this::onBackPressed);
        setContentView(root);
    }

    private int dp(int token) {
        return Math.round(TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, token,
                getResources().getDisplayMetrics()));
    }

    LinearLayout column() {
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        return box;
    }

    private TextView text(String value, boolean small) {
        TextView view = new TextView(this);
        view.setTextSize(TypedValue.COMPLEX_UNIT_SP, small ? caption : body);
        view.setTextColor(small ? muted : ink);
        view.setText(value);
        view.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
        view.setPadding(gap, gap, gap, gap);
        return view;
    }

    private Button button(String label, Runnable action) {
        Button button = new Button(this, null, android.R.attr.borderlessButtonStyle);
        button.setAllCaps(false);
        button.setTextSize(TypedValue.COMPLEX_UNIT_SP, body);
        button.setTextColor(ink);
        button.setText(label);
        button.setPadding(gap, gap, gap, gap);
        button.setMinHeight(head);
        button.setOnClickListener(v -> { if (!busy) action.run(); });
        return button;
    }

    void page(String title, Runnable previous) {
        layout(title, previous, null);
    }

    void layout(String title, Runnable previous, View surface) {
        dismissPrompt();
        back = previous;
        root.removeAllViews();
        LinearLayout bar = new LinearLayout(this);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        if (back != null) bar.addView(button("返回", previous), WRAP_CONTENT, WRAP_CONTENT);
        TextView heading = text(title, false);
        heading.setTypeface(Typeface.DEFAULT_BOLD);
        heading.setMinimumHeight(head);
        bar.addView(heading, new LinearLayout.LayoutParams(0, WRAP_CONTENT, 1));
        root.addView(bar);
        divider(root);
        content = column();
        if (surface == null) {
            ScrollView scroll = new ScrollView(this);
            scroll.addView(content);
            root.addView(scroll, new LinearLayout.LayoutParams(MATCH_PARENT, 0, 1));
        } else {
            root.addView(surface, new LinearLayout.LayoutParams(MATCH_PARENT, 0, 1));
            root.addView(content);
        }
        footer = text("", true);
        footer.setVisibility(View.GONE);
        footer.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        root.addView(footer);
    }

    private void divider(LinearLayout box) {
        View line = new View(this);
        line.setBackgroundColor(rule);
        box.addView(line, MATCH_PARENT, 1);
    }

    void status(String value) {
        footer.setText(value);
        footer.setVisibility(value.isEmpty() ? View.GONE : View.VISIBLE);
    }

    void note(String title, String detail) {
        content.addView(text(title, true));
        TextView value = text(detail, false);
        value.setTextIsSelectable(true);
        content.addView(value);
        divider(content);
    }

    void action(String title, Runnable action) {
        Button row = button(title, action);
        row.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
        content.addView(row, MATCH_PARENT, WRAP_CONTENT);
        divider(content);
    }

    void confirm(String title, String detail, String label, Runnable action) {
        dismissPrompt();
        dialog = new AlertDialog.Builder(this).setTitle(title).setMessage(detail)
                .setNegativeButton("取消", null).setPositiveButton(label, (d, i) -> {
                    if (!busy) action.run();
                }).create();
        dialog.getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        dialog.show();
    }

    void prompt(String title, String detail, String[] labels, String[] initial, Consumer<String[]> submit) {
        dismissPrompt();
        LinearLayout inputs = column();
        inputs.setPadding(gap, gap, gap, gap);
        EditText[] fields = new EditText[labels.length];
        for (int i = 0; i < fields.length; i++) {
            EditText value = fields[i] = new EditText(this);
            value.setSingleLine();
            value.setSaveEnabled(false);
            value.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
            value.setHint(labels[i]);
            value.setContentDescription(labels[i]);
            value.setText(initial[i]);
            inputs.addView(value);
        }
        dialog = new AlertDialog.Builder(this).setTitle(title).setMessage(detail).setView(inputs)
                .setNegativeButton("取消", null).setPositiveButton("继续", (d, i) -> {
                    String[] values = new String[fields.length];
                    for (int j = 0; j < fields.length; j++) values[j] = fields[j].getText().toString().trim();
                    if (!busy) submit.accept(values);
                }).create();
        dialog.getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        dialog.show();
    }

    void dismissPrompt() {
        if (dialog != null) dialog.dismiss();
        dialog = null;
    }

    @Override public void onBackPressed() {
        if (busy) return;
        if (back == null) super.onBackPressed();
        else back.run();
    }
}
