/*
 * SPDX-FileCopyrightText: 2020, microG Project Team
 * SPDX-License-Identifier: Apache-2.0
 */

package app.morphe.pot.helper.chimera;

import android.content.ComponentName;
import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Bundle;
import android.text.TextUtils;

import app.morphe.pot.helper.potokens.PoTokenService;

/**
 * Lets the client resolve this package's service intent, the way it does for the real Google
 * Play services. It exposes no data: the cursor is always empty and writes are no-ops.
 */
@SuppressWarnings("NullableProblems")
public class ServiceProvider extends ContentProvider {
    private static final String[] COLUMNS = { "version", "apkPath", "loaderPath", "apkDescStr" };
    private static final String SERVICE_ACTION = "app.morphe.pot.helper.potokens.service.START";

    @Override
    public boolean onCreate() {
        return false;
    }

    @Override
    public Bundle call(String method, String arg, Bundle extras) {
        if (extras != null && TextUtils.equals("serviceIntentCall", method)) {
            Context context = getContext();
            String serviceAction = extras.getString("serviceActionBundleKey");
            // The only service is ours, so the intent can be built directly. Asking the
            // PackageManager to resolve it would be an IPC to system_server on every call.
            if (context != null && SERVICE_ACTION.equals(serviceAction)) {
                Intent intent = new Intent(serviceAction);
                intent.setPackage(context.getPackageName());
                intent.setComponent(new ComponentName(context, PoTokenService.class));
                Bundle bundle = new Bundle(1);
                bundle.putParcelable("serviceResponseIntentKey", intent);
                return bundle;
            }
        }
        return super.call(method, arg, extras);
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] selectionArgs, String sortOrder) {
        return new MatrixCursor(COLUMNS);
    }

    @Override
    public String getType(Uri uri) {
        return "vnd.android.cursor.item/app.morphe.pot.helper.chimera";
    }

    @Override
    public Uri insert(Uri uri, ContentValues contentValues) {
        return uri;
    }

    @Override
    public int delete(Uri uri, String selection, String[] selectionArgs) {
        return 0;
    }

    @Override
    public int update(Uri uri, ContentValues contentValues, String selection, String[] selectionArgs) {
        return 0;
    }
}
