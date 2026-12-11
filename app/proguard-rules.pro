# The Rust core finds these by name through JNI (Java_app_morphe_pot_helper_NativeBinder_*,
# the static field POTOKENS), so R8 must not rename or remove them.
-keep class app.morphe.pot.helper.NativeBinder {
    public static final app.morphe.pot.helper.NativeBinder POTOKENS;
    native <methods>;
}
