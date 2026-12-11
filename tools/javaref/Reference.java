import app.morphe.pot.helper.potokens.parser.IntegrityToken;
import app.morphe.pot.helper.potokens.parser.Key;
import app.morphe.pot.helper.potokens.parser.KeySet;
import app.morphe.pot.helper.potokens.parser.PoTokenResult;

import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.List;
import javax.crypto.Cipher;
import javax.crypto.spec.GCMParameterSpec;
import javax.crypto.spec.SecretKeySpec;

/**
 * Re-runs PoTokenServiceImpl.buildPoTokenResult() of the original app on the host, with the
 * native output taken from a file and a fixed IV, using the original parser classes unchanged.
 *
 * Input file: one line per case: rawKeyHex descriptorHex tokenDataHex
 * Output: one line per case with the serialized PoTokenResult (hex).
 */
public class Reference {
    static byte[] hex(String s) {
        byte[] b = new byte[s.length() / 2];
        for (int i = 0; i < b.length; i++) b[i] = (byte) Integer.parseInt(s.substring(2 * i, 2 * i + 2), 16);
        return b;
    }

    static String hex(byte[] b) {
        StringBuilder sb = new StringBuilder();
        for (byte x : b) sb.append(String.format("%02x", x));
        return sb.toString();
    }

    // Copy of PoTokenServiceImpl.encrypt with the IV supplied instead of drawn from SecureRandom.
    static byte[] encrypt(byte[] rawKey, byte[] data, byte[] iv) throws Exception {
        KeySet ks = KeySet.parseFrom(rawKey);
        Key k = ks.keyList().get(0);
        Integer keyId = k.keyId();
        SecretKeySpec key = new SecretKeySpec(k.data().value().value(), "AES");
        byte[] result = new byte[data.length + 28];
        System.arraycopy(iv, 0, result, 0, 12);
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        // The app passes an IvParameterSpec, which Android's Conscrypt treats as a 128 bit tag GCM IV;
        // the JDK wants the explicit form.
        cipher.init(Cipher.ENCRYPT_MODE, key, new GCMParameterSpec(128, iv));
        cipher.doFinal(data, 0, data.length, result, 12);
        byte[] output = new byte[result.length + 5];
        output[0] = 1;
        byte[] identifier = ByteBuffer.allocate(5).put(output[0]).putInt(keyId).array();
        System.arraycopy(identifier, 0, output, 0, identifier.length);
        System.arraycopy(result, 0, output, identifier.length, result.length);
        return output;
    }

    public static void main(String[] args) throws Exception {
        byte[] iv = hex(args[1]);
        for (String line : Files.readAllLines(Paths.get(args[0]))) {
            if (line.isBlank()) continue;
            String[] p = line.trim().split(" ");
            IntegrityToken t = new IntegrityToken(encrypt(hex(p[0]), hex(p[1]), iv), hex(p[2]));
            System.out.println(hex(new PoTokenResult(t).toByteArray()));
        }
    }
}
