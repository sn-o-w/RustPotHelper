package android.util;

/** Host-side stand-in so that the original KeySet.java compiles outside Android. */
public class Pair<F, S> {
    public final F first;
    public final S second;
    public Pair(F first, S second) { this.first = first; this.second = second; }
}
