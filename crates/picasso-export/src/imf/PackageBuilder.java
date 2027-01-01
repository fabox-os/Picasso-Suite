// Picasso Suite adapter to the public Netflix Photon 5.0.1 API (Apache-2.0).
// Photon, OpenJPEG and CineCert asdcplib are independent, user-configured tools.
// This adapter extracts actual MXF descriptors and refuses any validator findings.
import com.netflix.imflibrary.IMFErrorLogger;
import com.netflix.imflibrary.IMFErrorLoggerImpl;
import com.netflix.imflibrary.app.IMFTrackFileCPLBuilder;
import com.netflix.imflibrary.app.IMPAnalyzer;
import com.netflix.imflibrary.st2067_2.Composition;
import com.netflix.imflibrary.st2067_2.IMFCompositionPlaylist;
import com.netflix.imflibrary.st2067_2.IMFEssenceComponentVirtualTrack;
import com.netflix.imflibrary.writerTools.IMPBuilder;
import java.nio.file.*;
import java.util.*;
import java.security.MessageDigest;
import java.io.InputStream;
import org.w3c.dom.Node;

public class PackageBuilder {
    private static byte[] hash(Path file) throws Exception {
        MessageDigest sha = MessageDigest.getInstance("SHA-1");
        try (InputStream input = Files.newInputStream(file)) {
            byte[] buffer = new byte[1 << 20];
            for (int n; (n = input.read(buffer)) > 0;) sha.update(buffer, 0, n);
        }
        return sha.digest();
    }
    private static void languages(Node node, Set<String> found) {
        if ("RFC5646SpokenLanguage".equals(node.getLocalName()))
            found.add(node.getTextContent().toLowerCase(Locale.ROOT));
        for (Node c=node.getFirstChild();c!=null;c=c.getNextSibling()) languages(c,found);
    }
    public static void main(String[] args) throws Exception {
        if (args.length < 5) throw new IllegalArgumentException("PackageBuilder package scratch title audioCount languages...");
        int audioCount = Integer.parseInt(args[3]);
        if (audioCount < 1 || audioCount > 8 || args.length != 4+audioCount) throw new IllegalArgumentException("Audio track count must be 1..8");
        Path output = Paths.get(args[0]);
        Path scratch = Paths.get(args[1]);
        String title = args[2];
        List<Composition.VirtualTrack> tracks = new ArrayList<>();
        Map<UUID, IMPBuilder.IMFTrackFileInfo> files = new HashMap<>();
        Map<UUID, List<Node>> descriptors = new HashMap<>();
        Composition.EditRate rate = new Composition.EditRate(24L, 1L);
        List<String> names = new ArrayList<>();
        names.add("VIDEO.mxf"); names.add("AUDIO.mxf");
        for (int n=2; n<=audioCount; n++) names.add(String.format(Locale.ROOT,"AUDIO-%03d.mxf", n));
        int index=0;
        for (String name : names) {
            Path file = output.resolve(name);
            IMFErrorLogger errors = new IMFErrorLoggerImpl();
            Path trackDirectory = Files.createDirectory(scratch.resolve(name));
            Path cpl = new IMFTrackFileCPLBuilder(trackDirectory, file).getCompositionPlaylist(errors);
            IMFCompositionPlaylist playlist = new IMFCompositionPlaylist(cpl);
            if (!errors.getErrors().isEmpty() || !playlist.getErrors().isEmpty())
                throw new IllegalStateException("Track metadata validation: " + errors.getErrors() + playlist.getErrors());
            for (var track : playlist.getEssenceVirtualTracks()) {
                tracks.add(new IMFEssenceComponentVirtualTrack(track.getTrackID(), track.getSequenceType(), track.getTrackFileResourceList(), rate));
                for (UUID id : track.getTrackResourceIds()) {
                    if (files.put(id, new IMPBuilder.IMFTrackFileInfo(hash(file), "http://www.w3.org/2000/09/xmldsig#sha1", name, Files.size(file), false)) != null)
                        throw new IllegalStateException("Duplicate MXF track identity");
                }
            }
            var fileDescriptors = playlist.getEssenceDescriptorDomNodeMap();
            if (index>0) {
                Set<String> found=new HashSet<>();
                for (List<Node> nodes:fileDescriptors.values()) for (Node node:nodes) languages(node,found);
                if (!found.equals(Set.of(args[3+index].toLowerCase(Locale.ROOT))))
                    throw new IllegalStateException("MCA language metadata mismatch for "+name+": "+found);
            }
            descriptors.putAll(fileDescriptors);
            index++;
        }
        if (tracks.size() != 1+audioCount || files.size() != 1+audioCount || descriptors.size() != 1+audioCount)
            throw new IllegalStateException("Unexpected image/audio track count");
        var issues = IMPBuilder.buildIMP_2016(title, "Picasso Suite", tracks, rate,
            "http://www.smpte-ra.org/schemas/2067-21/2016", files, output, descriptors);
        if (!issues.isEmpty()) throw new IllegalStateException("IMF authoring findings: " + issues);
        var report = IMPAnalyzer.analyzeDelivery(output);
        if (report.size() != 4+audioCount) throw new IllegalStateException("Unexpected independently analyzed package files: " + report.keySet());
        for (var entry : report.entrySet()) {
            System.out.println(entry.getKey() + ": " + entry.getValue());
            if (!entry.getValue().isEmpty()) throw new IllegalStateException("IMF package validation failed");
        }
    }
}
