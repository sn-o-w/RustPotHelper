# Keep JNI classes and methods in PoTokenServiceImpl
-keep class app.morphe.pot.helper.potokens.PoTokenServiceImpl {
    *;
}

# Keep Android components declared in the manifest
-keep class app.morphe.pot.helper.MainActivity { *; }
-keep class app.morphe.pot.helper.chimera.ServiceProvider { *; }
-keep class app.morphe.pot.helper.potokens.PoTokenService { *; }

# Keep SafeParcelable (org.microg.safeparcel uses reflection on CREATOR and @Field/@SafeParceled)
-keepclassmembers class * implements org.microg.safeparcel.SafeParcelable {
    public static final android.os.Parcelable$Creator CREATOR;
    @org.microg.safeparcel.SafeParceled *;
    @org.microg.safeparcel.SafeParcelable$Field *;
}
-keepnames class com.google.android.gms.** { *; }
-keepclassmembers class com.google.android.gms.** { *; }