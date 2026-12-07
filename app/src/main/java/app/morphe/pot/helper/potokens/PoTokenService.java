package app.morphe.pot.helper.potokens;

import android.app.Service;
import android.content.Intent;
import android.os.IBinder;
import android.os.Parcel;
import android.os.RemoteException;
import android.util.Log;

import com.google.android.gms.common.Feature;
import com.google.android.gms.common.api.Status;
import com.google.android.gms.common.api.internal.IStatusCallback;
import com.google.android.gms.common.internal.ConnectionInfo;
import com.google.android.gms.common.internal.GetServiceRequest;
import com.google.android.gms.common.internal.IGmsCallbacks;
import com.google.android.gms.common.internal.IGmsServiceBroker;
import com.google.android.gms.common.internal.ValidateAccountRequest;
import com.google.android.gms.potokens.PoToken;
import com.google.android.gms.potokens.internal.IPoTokensService;
import com.google.android.gms.potokens.internal.ITokenCallbacks;

import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

public class PoTokenService extends Service {
    private static final String TAG = "morphe: PoTokensService";
    private final Feature[] feature = { new Feature("PO_TOKENS", 1) };
    private final ConnectionInfo connectionInfo = new ConnectionInfo(feature);
    private final ExecutorService executor = Executors.newFixedThreadPool(2);
    private final IGmsServiceBroker broker;

    public PoTokenService() {
        broker = new IGmsServiceBroker.Stub() {
            @Override
            public void getService(IGmsCallbacks callback, GetServiceRequest request) throws RemoteException {
                int serviceId = request.serviceId;
                if (serviceId == 285 || serviceId == -1) {
                    handleServiceRequest(callback, request);
                } else {
                    Log.d(TAG, "Service not supported: " + request);
                    throw new IllegalArgumentException("Service not supported: " + request.serviceId);
                }
            }

            public void handleServiceRequest(IGmsCallbacks callback, GetServiceRequest request) throws RemoteException {
                Log.d(TAG, "bound by: " + request);

                IPoTokensService.Stub serviceImpl = new IPoTokensService.Stub() {
                    @Override
                    public void responseStatus(IStatusCallback callback, int code) throws RemoteException {
                        callback.onResult(Status.SUCCESS);
                    }

                    @Override
                    public void responseStatusToken(ITokenCallbacks callback, int code, byte[] bytes) {
                        executor.execute(() -> {
                            try {
                                byte[] result = PoTokenServiceImpl.buildPoTokenResult(code, bytes);
                                callback.responseToken(Status.SUCCESS, new PoToken(result));
                            } catch (RemoteException ex) {
                                Log.w(TAG, "responseToken failed", ex);
                            }
                        });
                    }
                };

                callback.onPostInitCompleteWithConnectionInfo(0, serviceImpl.asBinder(), connectionInfo);
            }

            @Override
            public void validateAccount(IGmsCallbacks callback, ValidateAccountRequest request) {
                throw new IllegalArgumentException("ValidateAccountRequest not supported");
            }

            @Override
            public boolean onTransact(int code, Parcel data, Parcel reply, int flags) throws RemoteException {
                if (super.onTransact(code, data, reply, flags)) return true;
                Log.d(TAG, "onTransact [unknown]: " + code + ", " + data + ", " + flags);
                return false;
            }
        };
    }

    @Override
    public IBinder onBind(Intent intent) {
        Log.d(TAG, "onBind: " + intent);
        return broker.asBinder();
    }

    @Override
    public void onDestroy() {
        executor.shutdownNow();
        super.onDestroy();
    }
}