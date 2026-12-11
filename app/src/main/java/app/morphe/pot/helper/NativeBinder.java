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

import android.os.Binder;
import android.os.Parcel;
import android.os.RemoteException;

/**
 * The only Java the binder service needs: Android delivers transactions to a Binder subclass.
 * Everything else, from parsing the request to answering the client, happens in Rust
 * (rust/src/android.rs).
 */
public final class NativeBinder extends Binder {
    static {
        System.loadLibrary("pot_helper");
    }

    /** IGmsServiceBroker, returned from the service's onBind. */
    public static final NativeBinder BROKER = new NativeBinder(0,
            "com.google.android.gms.common.internal.IGmsServiceBroker");

    /** IPoTokensService, handed to clients once they have been through the broker. */
    public static final NativeBinder POTOKENS = new NativeBinder(1,
            "com.google.android.gms.potokens.internal.IPoTokensService");

    private final int kind;

    private NativeBinder(int kind, String descriptor) {
        this.kind = kind;
        attachInterface(null, descriptor);
    }

    @Override
    protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
        // Unknown codes (interface descriptor query, dump, ...) fall through to Binder.
        return nativeTransact(kind, code, data, reply) || super.onTransact(code, data, reply, flags);
    }

    private static native boolean nativeTransact(int kind, int code, Parcel data, Parcel reply);

    /** Length of a freshly minted token, or -1 when the native core is broken. */
    public static native int selfTest();
}
