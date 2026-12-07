package app.morphe.pot.helper.potokens;

public final class PoTokenServiceImpl {
    static {
        // Loaded first by ART so the linker namespace resolves even with extractNativeLibs=false
        // and any JNI_OnLoad inside the Morphe binary runs.
        System.loadLibrary("pot_morphe");
        System.loadLibrary("pot");
    }

    private PoTokenServiceImpl() {
    }

    public static byte[] buildPoTokenResult(int code, byte[] bytes) {
        byte[] input = bytes != null ? bytes : new byte[0];
        byte[] result = buildPoTokenResultNative(code, input);
        return result != null ? result : new byte[0];
    }

    private static native byte[] buildPoTokenResultNative(int code, byte[] data);

    // Kept as a fallback if libpot_morphe.so uses RegisterNatives in JNI_OnLoad.
    private static native byte[][][] mintMorpheIntegrityTokens(byte[] data);
}