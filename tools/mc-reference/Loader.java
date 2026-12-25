package check;
public class Loader {
    public static void main(String[] args)throws Exception {
        var cl=new java.net.URLClassLoader(new java.net.URL[]{new java.io.File(".").toURI().toURL()});
        cl.loadClass("Run").getMethod("main",String[].class).invoke(null,(Object)args);
    }
}
